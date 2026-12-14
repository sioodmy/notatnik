// Non-interrupting live GLM-OCR orchestration controller for Kartka.
// Coordinates spatial stroke clustering, per-cluster debounce, accelerated conversion on move-away,
// instant auto-interrupt on edit/erase/Esc, animated morphing, atomic Undo/Redo, and Undo-loop suppression.

import {
  CaptureUpdateAction,
  convertToExcalidrawElements,
  getFreeDrawSvgPath,
  newElementWith,
  viewportCoordsToSceneCoords,
} from '@excalidraw/excalidraw';
import { formulaImage } from './formula.js';
import {
  boundsNearBounds,
  clusterHandwritingStrokes,
  elementBounds,
  isLikelySketchCluster,
  isMagicStroke,
  isOcrCandidateStroke,
  isSnappedStroke,
  planBlockPlacement,
  pointNearBounds,
  rasterizeCluster,
  SHEET_WIDTH,
} from './ocr_blocks.js';

function defaultSettings() {
  return {
    mode: 'auto',
    trigger: 'auto',
    delayMs: 1350,
    preset: 'builtin',
  };
}

function orderedFormulasAbove(elements, yLimit) {
  return elements
    .filter((el) => !el.isDeleted && typeof el.customData?.formula === 'string' && el.y <= yLimit + 8)
    .sort((a, b) => a.y - b.y || a.x - b.x)
    .map((el) => el.customData.formula);
}

function measureExcalidrawText(text, fontSize, fontFamily = 2, strokeColor = '#262423') {
  const [tmp] = convertToExcalidrawElements([
    {
      type: 'text',
      x: 0,
      y: 0,
      text,
      fontSize,
      fontFamily,
      strokeColor,
    },
  ]);
  return {
    width: tmp.width || Math.max(24, text.length * fontSize * 0.56),
    height: tmp.height || fontSize * 1.35,
  };
}

export function createOcrController({ api, bridge, host, animator, computeMath, onUiUpdate }) {
  let settings = defaultSettings();
  let backendState = {
    enabled: false,
    status: 'off',
    progress: 0,
    detail: '',
    error: '',
    ramMb: 0,
    preset: 'builtin',
    presetLabel: 'Wbudowany',
    presetSizeMb: 1368,
    modelReady: false,
    installedPresets: [],
    hasBinary: true,
    backend: '',
    presets: [],
  };

  let disposed = false;
  let isDrawing = false;
  let jobSeq = 0;

  // Stroke lifecycle tracking
  const firstSeenAt = new Map(); // strokeId -> timestamp (for mouse strokes lacking customData.createdAt)
  const baselineIds = new Set(); // strokes already present when OCR was turned ON
  const suppressedIds = new Set(); // strokes restored via Undo (or intentionally cancelled) -> don't auto-reconvert!
  const rejectedClusters = new Set(); // retry when the handwriting changes or is selected manually
  const committedBatches = []; // [{ strokeIds, outputIds, updatedTargetId, prevText, prevFormula }]

  // Active timers, jobs, and morphs
  const pendingTimers = new Map(); // clusterKey -> { timer, cluster, strokeIdSet }
  const manualQueue = []; // clusters waiting for sequential processing
  let activeJob = null; // { jobId, cluster, strokeIdSet, manual, startedAt }
  const activeMorphs = new Map();

  // UI feedback state
  let recentConversion = null; // { label, summary, ts, canUndo }
  let recentTimer = 0;
  let lastError = '';
  let lastUiSignature = '';

  function publishUi() {
    if (disposed || !onUiUpdate) return;
    const activeCount = (activeJob ? 1 : 0) + activeMorphs.size;
    let phase = 'idle';
    if (activeMorphs.size > 0) phase = 'morphing';
    else if (activeJob) phase = 'recognizing';
    else if (pendingTimers.size > 0 && backendState.enabled && settings.trigger === 'auto') phase = 'waiting';

    const ui = {
      backend: backendState,
      settings: { ...settings },
      phase,
      activeCount,
      queuedCount: manualQueue.length + pendingTimers.size,
      recentConversion,
      lastError,
      canCancel: Boolean(activeJob || activeMorphs.size > 0 || manualQueue.length > 0 || pendingTimers.size > 0),
    };
    // Excalidraw calls onChange for all kinds of internal churn. Publishing a fresh
    // object every time re-rendered the sheet and fed the change stream back into
    // itself (React "maximum update depth"), so only emit material UI changes.
    const signature = JSON.stringify(ui);
    if (signature === lastUiSignature) return;
    lastUiSignature = signature;
    onUiUpdate(ui);
  }

  function showRecent(label, summary, canUndo = true) {
    clearTimeout(recentTimer);
    recentConversion = { label, summary, canUndo, ts: Date.now() };
    publishUi();
    recentTimer = window.setTimeout(() => {
      recentConversion = null;
      publishUi();
    }, 4500);
  }

  function activeScene() {
    return api.getSceneElements().filter((el) => !el.isDeleted);
  }

  function getStrokeTimestamp(el) {
    if (el.customData?.createdAt) return Number(el.customData.createdAt);
    if (!firstSeenAt.has(el.id)) firstSeenAt.set(el.id, Date.now());
    return firstSeenAt.get(el.id);
  }

  function enrichStroke(el) {
    if (el.customData?.createdAt) return el;
    return {
      ...el,
      customData: { ...(el.customData || {}), createdAt: getStrokeTimestamp(el) },
    };
  }

  function clearAllTimers(suppress = false) {
    for (const entry of pendingTimers.values()) {
      clearTimeout(entry.timer);
      // Esc/cancel during the quiet pause must keep this ink as ink, not let the
      // next scene change recreate the timer.
      if (suppress) {
        for (const id of entry.strokeIdSet) suppressedIds.add(id);
      }
    }
    pendingTimers.clear();
  }

  function abortMorph(jobId, suppressStrokes = false) {
    const m = activeMorphs.get(jobId);
    if (!m) return;
    activeMorphs.delete(jobId);
    animator.cancel(jobId);
    if (suppressStrokes) {
      for (const id of m.strokeIdSet) suppressedIds.add(id);
    }
    publishUi();
  }

  function abortActiveJob(suppressStrokes = false) {
    if (!activeJob) return;
    const job = activeJob;
    activeJob = null;
    animator.stopScan(job.jobId);
    bridge.ocrCancel(job.jobId);
    if (suppressStrokes) {
      for (const id of job.strokeIdSet) suppressedIds.add(id);
    }
    publishUi();
  }

  function cancelAll(suppressCurrent = true) {
    clearAllTimers(suppressCurrent);
    manualQueue.length = 0;
    if (activeJob) abortActiveJob(suppressCurrent);
    for (const jobId of [...activeMorphs.keys()]) {
      abortMorph(jobId, suppressCurrent);
    }
    bridge.ocrCancel('');
    animator.cancelAll();
    publishUi();
  }

  function isStrokeBusy(id) {
    if (activeJob?.strokeIdSet.has(id)) return true;
    for (const m of activeMorphs.values()) {
      if (m.strokeIdSet.has(id)) return true;
    }
    for (const q of manualQueue) {
      if (q.strokeIds.includes(id)) return true;
    }
    return false;
  }

  function flushDeferredCommits() {
    if (isDrawing) return;
    for (const [jobId, morph] of [...activeMorphs]) {
      if (morph.readyToCommit && !morph.committed) {
        commitMorph(jobId);
      }
    }
  }

  function commitMorph(jobId) {
    const morph = activeMorphs.get(jobId);
    if (!morph || morph.committed) return;

    const all = api.getSceneElementsIncludingDeleted();
    const active = all.filter((el) => !el.isDeleted);
    const activeById = new Map(active.map((el) => [el.id, el]));

    // Safety check 1: ensure none of the source strokes were erased while morphing
    for (const id of morph.strokeIdSet) {
      if (!activeById.has(id)) {
        abortMorph(jobId, false);
        return;
      }
    }

    // Safety check 2: ensure user didn't add a new stroke right on top of this cluster during the morph
    for (const el of active) {
      if (el.type !== 'freedraw' || morph.strokeIdSet.has(el.id)) continue;
      if (!isOcrCandidateStroke(el)) continue;
      const ts = getStrokeTimestamp(el);
      if (ts >= morph.startedAt - 60 && boundsNearBounds(elementBounds(el), morph.cluster.bounds, 22, 16)) {
        abortMorph(jobId, false);
        scheduleAutoScan();
        return;
      }
    }

    morph.committed = true;
    activeMorphs.delete(jobId);

    const { plan, filesToAdd, cluster } = morph;
    if (filesToAdd.length) {
      api.addFiles(filesToAdd);
    }

    let nextElements = all.map((el) =>
      morph.strokeIdSet.has(el.id) ? newElementWith(el, { isDeleted: true }) : el,
    );
    const outputIds = [];
    let batchRecord = {
      strokeIds: [...morph.strokeIdSet],
      outputIds,
      updatedTargetId: null,
      prevText: null,
      prevFormula: null,
    };

    if (plan.action === 'append_text') {
      const target = activeById.get(plan.targetId);
      if (!target) {
        animator.cancel(jobId);
        publishUi();
        return;
      }
      const dims = measureExcalidrawText(
        plan.nextText,
        target.fontSize || 20,
        target.fontFamily || 2,
        target.strokeColor || '#262423',
      );
      batchRecord.updatedTargetId = target.id;
      batchRecord.prevText = target.text;
      nextElements = nextElements.map((el) =>
        el.id === target.id
          ? newElementWith(el, {
              text: plan.nextText,
              originalText: plan.nextText,
              width: dims.width,
              height: dims.height,
            })
          : el,
      );
      showRecent('Dopisano do bloku', plan.nextText.split('\n').at(-1).slice(0, 34));
    } else if (plan.action === 'update_math_suffix' && morph.updatedMathEl) {
      const target = activeById.get(plan.targetId);
      if (!target) {
        animator.cancel(jobId);
        publishUi();
        return;
      }
      batchRecord.updatedTargetId = target.id;
      batchRecord.prevFormula = target.customData?.formula || '';
      nextElements = nextElements.map((el) => (el.id === target.id ? morph.updatedMathEl : el));
      showRecent('Przeliczono jednostkę', '');
    } else if (plan.action === 'create') {
      nextElements = [...nextElements, ...morph.createdElements];
      for (const el of morph.createdElements) outputIds.push(el.id);
      const mathCount = morph.createdElements.filter((el) => el.customData?.formula).length;
      const firstLabel = mathCount > 0 ? (mathCount > 1 ? `Zamieniono ${mathCount} wzory` : 'Obliczono wzór') : 'Zamieniono na tekst';
      const summary = morph.createdElements.find((el) => el.type === 'text')?.text || '';
      showRecent(firstLabel, summary.split('\n')[0].slice(0, 36));
    }

    committedBatches.push(batchRecord);
    if (committedBatches.length > 40) committedBatches.shift();

    // Single atomic history capture -> ONE Ctrl+Z restores every handwritten stroke & removes converted block!
    api.updateScene({
      elements: nextElements,
      captureUpdate: CaptureUpdateAction.IMMEDIATELY,
    });

    animator.cancel(jobId);
    publishUi();
    pumpQueue();
  }

  function startJob(cluster, manual = false) {
    if (disposed || !backendState.enabled) return;
    if (backendState.status !== 'ready' && backendState.status !== 'standby') return;

    const jobId = `ocr-${++jobSeq}`;
    const strokeIdSet = new Set(cluster.strokeIds);
    const active = activeScene();
    const existingFormulas = orderedFormulasAbove(active, cluster.bounds.top);
    const crop = rasterizeCluster(cluster, getFreeDrawSvgPath);
    if (!crop.base64) return;

    // Optional deterministic mock text hint from test elements
    const mockText = cluster.strokes.find((s) => s.customData?.ocrMockText)?.customData.ocrMockText;

    activeJob = {
      jobId,
      cluster,
      strokeIdSet,
      manual,
      startedAt: Date.now(),
    };

    animator.startScan(jobId, cluster);
    publishUi();

    bridge.ocrRecognize(
      JSON.stringify({
        jobId,
        imageBase64: crop.base64,
        mode: settings.mode,
        existingFormulas,
        ...(mockText ? { mockText } : {}),
      }),
    );
  }

  function pumpQueue() {
    if (disposed || activeJob || !backendState.enabled) return;
    if (backendState.status !== 'ready' && backendState.status !== 'standby') return;
    while (manualQueue.length) {
      const next = manualQueue.shift();
      // Confirm strokes still exist and aren't busy
      const activeIds = new Set(activeScene().map((el) => el.id));
      if (next.strokeIds.every((id) => activeIds.has(id) && !isStrokeBusy(id))) {
        startJob(next, true);
        return;
      }
    }
  }

  async function handleOcrResult(result) {
    if (disposed) return;
    if (!activeJob || activeJob.jobId !== result.jobId) return;

    const job = activeJob;
    activeJob = null;
    animator.stopScan(job.jobId);

    if (!result.ok || result.cancelled) {
      if (!result.cancelled && result.error) {
        lastError = result.error;
      }
      publishUi();
      pumpQueue();
      return;
    }

    lastError = '';
    const rawItems = Array.isArray(result.items) ? result.items : [];
    if (!rawItems.length) {
      rejectedClusters.add(job.cluster.key);
      if (result.decision === 'unrecognized_math') {
        lastError = 'Nie udało się odczytać wzoru';
        showRecent(lastError, '', false);
      }
      publishUi();
      pumpQueue();
      return;
    }

    // Re-check that strokes still exist and haven't been modified
    const active = activeScene();
    const activeById = new Map(active.map((el) => [el.id, el]));
    if (!job.cluster.strokeIds.every((id) => activeById.has(id))) {
      publishUi();
      pumpQueue();
      return;
    }

    // Pre-render MathJax SVG cards for any math items so placement knows exact pixel dimensions!
    const preparedItems = rawItems.map((item) => {
      if (item.kind === 'math') {
        const rendered = formulaImage(item.formula, item.computed);
        return {
          ...item,
          rendered,
          cardWidth: rendered.width,
          cardHeight: rendered.height,
        };
      }
      return item;
    });

    const otherElements = active.filter((el) => !job.strokeIdSet.has(el.id));
    const plan = planBlockPlacement(job.cluster, preparedItems, otherElements, SHEET_WIDTH);
    if (plan.action === 'none') {
      publishUi();
      pumpQueue();
      return;
    }

    const filesToAdd = [];
    const createdElements = [];
    const previewTargets = [];
    let updatedMathEl = null;

    if (plan.action === 'append_text') {
      const target = activeById.get(plan.targetId);
      if (!target) {
        publishUi();
        pumpQueue();
        return;
      }
      const dims = measureExcalidrawText(
        plan.nextText,
        target.fontSize || 20,
        target.fontFamily || 2,
        target.strokeColor || '#262423',
      );
      previewTargets.push({
        kind: 'text',
        text: plan.nextText,
        x: target.x,
        y: target.y,
        width: dims.width,
        height: dims.height,
        fontSize: target.fontSize || 20,
        strokeColor: target.strokeColor || '#262423',
      });
    } else if (plan.action === 'update_math_suffix') {
      const target = activeById.get(plan.targetId);
      if (!target) {
        publishUi();
        pumpQueue();
        return;
      }
      try {
        const above = orderedFormulasAbove(otherElements.filter((e) => e.id !== target.id), target.y);
        const vals = await computeMath([...above, plan.nextFormula]);
        const value = vals[vals.length - 1];
        if (!value || value.error) {
          publishUi();
          pumpQueue();
          return;
        }
        const img = formulaImage(plan.nextFormula, value);
        filesToAdd.push(img.file);
        const signature = JSON.stringify(value);
        const customData = {
          formula: plan.nextFormula,
          renderedSource: plan.nextFormula,
          renderVersion: 3,
          signature,
          ocr: { kind: 'math', rawText: result.rawText || '' },
        };
        const [replacement] = convertToExcalidrawElements(
          [
            {
              type: 'image',
              id: target.id,
              x: target.x,
              y: target.y,
              width: img.width,
              height: img.height,
              fileId: img.file.id,
              status: 'saved',
              customData,
            },
          ],
          { regenerateIds: false },
        );
        Object.assign(replacement, {
          customData,
          angle: target.angle,
          index: target.index,
          groupIds: target.groupIds,
          version: target.version + 1,
        });
        updatedMathEl = replacement;
        previewTargets.push({
          kind: 'math',
          dataURL: img.file.dataURL,
          x: target.x,
          y: target.y,
          width: img.width,
          height: img.height,
        });
      } catch {
        publishUi();
        pumpQueue();
        return;
      }
    } else if (plan.action === 'create') {
      for (const p of plan.placements) {
        if (p.kind === 'math') {
          const matched = preparedItems.find((it) => it.kind === 'math' && it.formula === p.formula);
          const img = matched?.rendered || formulaImage(p.formula, p.computed);
          filesToAdd.push(img.file);
          const signature = JSON.stringify(p.computed);
          const customData = {
            formula: p.formula,
            renderedSource: p.formula,
            renderVersion: 3,
            signature,
            ocr: { kind: 'math', rawText: result.rawText || '' },
          };
          const [el] = convertToExcalidrawElements([
            {
              type: 'image',
              x: p.x,
              y: p.y,
              width: img.width,
              height: img.height,
              fileId: img.file.id,
              status: 'saved',
              customData,
            },
          ]);
          el.customData = customData;
          createdElements.push(el);
          previewTargets.push({
            kind: 'math',
            dataURL: img.file.dataURL,
            x: p.x,
            y: p.y,
            width: img.width,
            height: img.height,
          });
        } else if (p.kind === 'text') {
          const [el] = convertToExcalidrawElements([
            {
              type: 'text',
              x: p.x,
              y: p.y,
              text: p.text,
              fontSize: p.fontSize || 20,
              fontFamily: 2,
              strokeColor: p.strokeColor || '#262423',
              customData: { ocr: { kind: 'text', rawText: result.rawText || '' } },
            },
          ]);
          el.customData = { ocr: { kind: 'text', rawText: result.rawText || '' } };
          createdElements.push(el);
          previewTargets.push({
            kind: 'text',
            text: p.text,
            x: el.x,
            y: el.y,
            width: el.width,
            height: el.height,
            fontSize: el.fontSize,
            strokeColor: el.strokeColor,
          });
        }
      }
    }

    if (!previewTargets.length) {
      publishUi();
      pumpQueue();
      return;
    }

    const morphEntry = {
      jobId: job.jobId,
      cluster: job.cluster,
      strokeIdSet: job.strokeIdSet,
      plan,
      filesToAdd,
      createdElements,
      updatedMathEl,
      startedAt: Date.now(),
      readyToCommit: false,
      committed: false,
    };
    activeMorphs.set(job.jobId, morphEntry);
    publishUi();

    await animator.startMorph(job.jobId, {
      strokes: job.cluster.strokes,
      targets: previewTargets,
      onDone: () => {
        if (!activeMorphs.has(job.jobId)) return;
        morphEntry.readyToCommit = true;
        if (!isDrawing) {
          commitMorph(job.jobId);
        }
      },
    });
  }

  function detectUndoAndSuppress(allElements) {
    if (!committedBatches.length) return;
    const byId = new Map(allElements.map((el) => [el.id, el]));
    for (const batch of committedBatches) {
      const strokesRestored = batch.strokeIds.some((id) => {
        const el = byId.get(id);
        return el && !el.isDeleted;
      });
      if (!strokesRestored) continue;
      const outputsGone =
        batch.outputIds.length > 0
          ? batch.outputIds.every((id) => {
              const el = byId.get(id);
              return !el || el.isDeleted;
            })
          : batch.updatedTargetId
            ? (() => {
                const t = byId.get(batch.updatedTargetId);
                if (!t) return true;
                if (batch.prevText !== null) return t.text === batch.prevText;
                if (batch.prevFormula !== null) return t.customData?.formula === batch.prevFormula;
                return false;
              })()
            : false;
      if (outputsGone) {
        // User undid this OCR conversion -> keep their original handwriting untouched!
        for (const id of batch.strokeIds) suppressedIds.add(id);
        recentConversion = null;
      }
    }
  }

  function scheduleAutoScan(acceleratedFocusPoint = null) {
    if (disposed || !backendState.enabled || settings.trigger !== 'auto') return;
    if (backendState.status !== 'ready' && backendState.status !== 'standby') return;

    const active = activeScene();
    const candidateStrokes = [];
    const auxBars = [];

    for (const el of active) {
      if (el.type !== 'freedraw') continue;
      getStrokeTimestamp(el);
      if (isSnappedStroke(el)) {
        if (isMagicStroke(el) && !baselineIds.has(el.id) && !suppressedIds.has(el.id) && !isStrokeBusy(el.id)) {
          auxBars.push(enrichStroke(el));
        }
        continue;
      }
      if (!isOcrCandidateStroke(el)) continue;
      if (baselineIds.has(el.id) || suppressedIds.has(el.id) || isStrokeBusy(el.id)) continue;
      candidateStrokes.push(enrichStroke(el));
    }

    const clusters = clusterHandwritingStrokes(candidateStrokes, auxBars).filter(
      (c) => !isLikelySketchCluster(c),
    );
    const validKeys = new Set(clusters.map((c) => c.key));
    for (const key of rejectedClusters) {
      if (!validKeys.has(key)) rejectedClusters.delete(key);
    }

    // Drop stale timers whose cluster membership changed or disappeared
    for (const [key, entry] of [...pendingTimers]) {
      if (!validKeys.has(key)) {
        clearTimeout(entry.timer);
        pendingTimers.delete(key);
      }
    }

    const now = Date.now();
    for (const cluster of clusters) {
      if (rejectedClusters.has(cluster.key)) continue;
      const userMovedAway =
        acceleratedFocusPoint && !pointNearBounds(acceleratedFocusPoint.x, acceleratedFocusPoint.y, cluster.bounds, 54);
      const existing = pendingTimers.get(cluster.key);

      // If user started writing in a completely different block/line, accelerate this finished cluster!
      if (userMovedAway) {
        if (existing) clearTimeout(existing.timer);
        const quickDelay = Math.min(340, settings.delayMs);
        const timer = window.setTimeout(() => {
          pendingTimers.delete(cluster.key);
          if (activeJob) {
            manualQueue.push(cluster);
          } else {
            startJob(cluster, false);
          }
          publishUi();
        }, quickDelay);
        pendingTimers.set(cluster.key, { timer, cluster, strokeIdSet: new Set(cluster.strokeIds) });
        continue;
      }

      if (existing) continue;

      const elapsed = cluster.lastStrokeAt ? Math.max(0, now - cluster.lastStrokeAt) : 0;
      const waitMs = Math.max(260, settings.delayMs - elapsed);
      const timer = window.setTimeout(() => {
        pendingTimers.delete(cluster.key);
        if (activeJob) {
          manualQueue.push(cluster);
        } else {
          startJob(cluster, false);
        }
        publishUi();
      }, waitMs);
      pendingTimers.set(cluster.key, { timer, cluster, strokeIdSet: new Set(cluster.strokeIds) });
    }
    publishUi();
  }

  function handleStrokeStart(scenePt) {
    isDrawing = true;
    if (recentConversion) {
      clearTimeout(recentTimer);
      recentConversion = null;
      publishUi();
    }
    if (!backendState.enabled || !scenePt) return;

    // 1. If user resumes writing ON or right NEXT TO an in-flight scanning job -> instant cancel & re-merge!
    if (activeJob && pointNearBounds(scenePt.x, scenePt.y, activeJob.cluster.bounds, 34)) {
      abortActiveJob(false);
    }

    // 2. If user writes ON or right NEXT TO an active morph animation -> instant cancel before commit!
    for (const [jobId, morph] of [...activeMorphs]) {
      if (pointNearBounds(scenePt.x, scenePt.y, morph.cluster.bounds, 34)) {
        abortMorph(jobId, false);
      }
    }

    // 3. Cancel pending timer for any cluster being edited, and ACCELERATE finished clusters far away!
    for (const [key, entry] of [...pendingTimers]) {
      if (pointNearBounds(scenePt.x, scenePt.y, entry.cluster.bounds, 36)) {
        clearTimeout(entry.timer);
        pendingTimers.delete(key);
      }
    }
    scheduleAutoScan(scenePt);
  }

  function handleStrokeEnd(committedStroke) {
    isDrawing = false;
    if (committedStroke) {
      firstSeenAt.set(committedStroke.id, Date.now());
      // If user wrote right onto a previously suppressed/baseline cluster, un-suppress nearby strokes?
      // Keep baseline/suppressed strokes safe unless user explicitly uses manual recognize!
    }
    flushDeferredCommits();
    scheduleAutoScan();
  }

  // Also observe mouse/trackpad freedraw strokes (which go directly to Excalidraw rather than pen.js!)
  function onPointerDown(e) {
    if (e.pointerType === 'pen' || e.button !== 0 || !e.target.matches('canvas')) return;
    const st = api.getAppState();
    if (st.activeTool?.type !== 'freedraw') return;
    const pt = viewportCoordsToSceneCoords({ clientX: e.clientX, clientY: e.clientY }, st);
    handleStrokeStart(pt);
  }
  function onPointerUp(e) {
    if (e.pointerType === 'pen') return;
    if (isDrawing) {
      isDrawing = false;
      flushDeferredCommits();
      scheduleAutoScan();
    }
  }
  host.addEventListener('pointerdown', onPointerDown, true);
  window.addEventListener('pointerup', onPointerUp, true);
  window.addEventListener('pointercancel', onPointerUp, true);

  function onSceneChange(allElements) {
    if (disposed) return;

    // 1. Detect Ctrl+Z Undo of previously converted OCR batches so we NEVER re-convert undone ink!
    detectUndoAndSuppress(allElements);

    const active = allElements.filter((el) => !el.isDeleted);
    const activeIds = new Set(active.map((el) => el.id));

    // 2. If any stroke in an active job or morph was erased/deleted, abort immediately!
    if (activeJob && ![...activeJob.strokeIdSet].every((id) => activeIds.has(id))) {
      abortActiveJob(false);
    }
    for (const [jobId, morph] of [...activeMorphs]) {
      if (![...morph.strokeIdSet].every((id) => activeIds.has(id))) {
        abortMorph(jobId, false);
      }
    }

    // 3. Check if any brand-new magic stroke appeared touching an active job/morph
    for (const el of active) {
      if (el.type !== 'freedraw' || firstSeenAt.has(el.id)) continue;
      firstSeenAt.set(el.id, Number(el.customData?.createdAt || Date.now()));
      if (!isOcrCandidateStroke(el)) {
        baselineIds.add(el.id);
        continue;
      }
      const eb = elementBounds(el);
      if (activeJob && !activeJob.strokeIdSet.has(el.id) && boundsNearBounds(eb, activeJob.cluster.bounds, 26, 18)) {
        abortActiveJob(false);
      }
      for (const [jobId, morph] of [...activeMorphs]) {
        if (!morph.strokeIdSet.has(el.id) && boundsNearBounds(eb, morph.cluster.bounds, 26, 18)) {
          abortMorph(jobId, false);
        }
      }
    }

    if (backendState.enabled && settings.trigger === 'auto' && !isDrawing) {
      scheduleAutoScan();
    }
  }

  // Subscribe to Python backend signals
  const onBackendState = (raw) => {
    try {
      const next = JSON.parse(raw);
      const wasEnabled = backendState.enabled;
      const prevStatus = backendState.status;
      backendState = { ...backendState, ...next };
      if (next.error) lastError = next.error;
      else if (prevStatus !== 'ready' && next.status === 'ready') lastError = '';

      if (!wasEnabled && backendState.enabled) {
        // Keep pre-existing non-magic strokes untouched; fresh magic strokes drawn while loading stay queued!
        for (const el of activeScene()) {
          if (el.type === 'freedraw' && !isMagicStroke(el)) baselineIds.add(el.id);
        }
      }
      if (!backendState.enabled) {
        cancelAll(false);
      } else if (prevStatus !== 'ready' && backendState.status === 'ready') {
        pumpQueue();
        if (settings.trigger === 'auto') scheduleAutoScan();
      }
      publishUi();
    } catch {
      // ignore malformed signal
    }
  };

  const onBackendResult = (raw) => {
    try {
      handleOcrResult(JSON.parse(raw));
    } catch {
      // ignore
    }
  };

  bridge.ocrStateChanged.connect(onBackendState);
  bridge.ocrResult.connect(onBackendResult);

  // Mark initial loaded strokes as baseline immediately
  for (const el of activeScene()) {
    if (el.type === 'freedraw') {
      firstSeenAt.set(el.id, Number(el.customData?.createdAt || 0));
      baselineIds.add(el.id);
    }
  }
  bridge.ocrQueryState();

  function enqueueManualClusters(strokeEls, auxBarEls = []) {
    if (!strokeEls.length) return 0;
    for (const s of strokeEls) {
      baselineIds.delete(s.id);
      suppressedIds.delete(s.id);
    }
    const clusters = clusterHandwritingStrokes(
      strokeEls.map(enrichStroke),
      auxBarEls.map(enrichStroke),
    );
    if (!clusters.length) return 0;
    for (const c of clusters) manualQueue.push(c);
    if (!backendState.enabled) {
      bridge.ocrEnable('');
    } else {
      pumpQueue();
    }
    publishUi();
    return clusters.length;
  }

  return {
    enable() {
      settings = defaultSettings();
      lastError = '';
      for (const el of activeScene()) {
        if (el.type === 'freedraw' && !isMagicStroke(el)) baselineIds.add(el.id);
      }
      bridge.ocrEnable('');
      publishUi();
    },

    disable() {
      cancelAll(false);
      lastError = '';
      recentConversion = null;
      bridge.ocrDisable();
      publishUi();
    },

    setMagicToolActive(active) {
      if (active) {
        if (!backendState.enabled) {
          this.enable();
        }
      } else if (backendState.enabled && pendingTimers.size > 0) {
        // Accelerate pending magic handwriting conversion when switching away to another tool.
        scheduleAutoScan({ x: -1e6, y: -1e6 });
      }
    },

    updateSettings(patch) {
      if (patch.mode && patch.mode !== settings.mode) rejectedClusters.clear();
      settings = { ...settings, ...patch, preset: 'builtin' };
      if (settings.trigger === 'manual') {
        clearAllTimers();
      } else if (backendState.enabled) {
        scheduleAutoScan();
      }
      publishUi();
    },

    convertSelected() {
      const selIds = new Set(Object.keys(api.getAppState().selectedElementIds || {}));
      if (!selIds.size) return 0;
      const active = activeScene();
      const selectedInk = active.filter((el) => selIds.has(el.id) && isOcrCandidateStroke(el));
      const selectedBars = active.filter((el) => selIds.has(el.id) && isSnappedStroke(el));
      return enqueueManualClusters(selectedInk, selectedBars);
    },

    convertAll() {
      const active = activeScene();
      const ink = active.filter((el) => isOcrCandidateStroke(el) && !isStrokeBusy(el.id));
      const bars = active.filter((el) => isSnappedStroke(el) && !isStrokeBusy(el.id));
      return enqueueManualClusters(ink, bars);
    },

    cancelAll() {
      cancelAll(true);
    },

    dismissRecent() {
      clearTimeout(recentTimer);
      recentConversion = null;
      publishUi();
    },

    onStrokeStart: handleStrokeStart,
    onStrokeEnd: handleStrokeEnd,
    onSceneChange,

    isActive() {
      return Boolean(activeJob || activeMorphs.size > 0 || manualQueue.length > 0 || pendingTimers.size > 0);
    },

    dispose() {
      disposed = true;
      clearTimeout(recentTimer);
      cancelAll(false);
      host.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('pointerup', onPointerUp, true);
      window.removeEventListener('pointercancel', onPointerUp, true);
      bridge.ocrStateChanged.disconnect(onBackendState);
      bridge.ocrResult.disconnect(onBackendResult);
    },
  };
}
