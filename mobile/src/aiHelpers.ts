/** Pure, platform-agnostic helpers shared by Gemma 3 1B, Whisper-Small, and Piper TTS runtimes (and unit-tested in Node). */

export type ParsedToolCall = {
  type: 'function';
  id: string;
  function: { name: string; arguments: string };
};

export function cleanWhisperTranscript(raw: string): string {
  return raw
    .split('\n')
    .map(line => line.replace(/^\[[^\]]*-->[^\]]*\]\s*/, '').trim())
    .filter(line => line && !/^[\[(](?:BLANK_AUDIO|SILENCE)[\])]$/i.test(line))
    .join(' ')
    .trim();
}

export function cleanForSpeech(markdown: string): string {
  let inCode = false;
  const lines: string[] = [];
  for (const raw of markdown.split('\n')) {
    const trimmed = raw.trim();
    if (trimmed.startsWith('```')) {
      inCode = !inCode;
      continue;
    }
    if (inCode || !trimmed) continue;
    const s = trimmed
      .replace(/^#+\s*/, '')
      .replace(/^>\s*/, '')
      .replace(/^-\s*\[[ xX]\]\s*/, '')
      .replace(/^[-*•]\s+/, '')
      .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
      .replace(/[*_`~]/g, '')
      .trim();
    if (s) lines.push(s);
  }
  return lines
    .map((line, i) => (i < lines.length - 1 && !/[.!?:;]$/.test(line) ? `${line}.` : line))
    .join(' ')
    .trim();
}

export function splitSpeechChunks(text: string): string[] {
  const cleaned = cleanForSpeech(text);
  if (!cleaned) return [];
  const chunks: string[] = [];
  let cur = '';
  for (const ch of cleaned) {
    cur += ch;
    if ((ch === '.' || ch === '!' || ch === '?') && cur.length >= 28) {
      if (cur.trim()) chunks.push(cur.trim());
      cur = '';
    } else if (cur.length >= 180 && (ch === ',' || ch === ';' || ch === ':')) {
      if (cur.trim()) chunks.push(cur.trim());
      cur = '';
    }
  }
  if (cur.trim()) chunks.push(cur.trim());
  return chunks;
}

export function computeEnvelope(samples: number[], sampleRate: number): { envelope: number[]; durationSecs: number } {
  const rate = Math.max(8000, sampleRate || 22050);
  const durationSecs = samples.length / rate;
  const step = Math.max(1, Math.floor(rate / 30));
  const envelope: number[] = [];
  for (let i = 0; i < samples.length; i += step) {
    let sumSq = 0;
    const end = Math.min(samples.length, i + step);
    for (let j = i; j < end; j++) {
      const s = samples[j];
      sumSq += s * s;
    }
    const rms = Math.sqrt(sumSq / Math.max(1, end - i));
    envelope.push(Math.min(1, rms * 3.4));
  }
  return { envelope: envelope.length ? envelope : [0.2], durationSecs };
}

const WEEKDAYS_PL = ['niedziela', 'poniedziałek', 'wtorek', 'środa', 'czwartek', 'piątek', 'sobota'];
const WEEKDAYS_EN = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];

export function buildSystemPrompt(
  todayStr: string,
  scopeBookName: string | undefined,
  en: boolean,
  voiceMode: boolean,
): string {
  const base = new Date(`${todayStr}T12:00:00`);
  const lines: string[] = [];
  for (let i = 0; i < 14; i++) {
    const d = new Date(base.getTime() + i * 86_400_000);
    const iso = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
    const wd = en ? WEEKDAYS_EN[d.getDay()] : WEEKDAYS_PL[d.getDay()];
    const tag = i === 0 ? (en ? ' (today)' : ' (dziś)') : i === 1 ? (en ? ' (tomorrow)' : ' (jutro)') : '';
    lines.push(`- ${iso}: ${wd}${tag}`);
  }
  const cal = lines.join('\n');
  const voiceRule = voiceMode
    ? en
      ? '\n- VOICE MODE (Sputnik): Your answer will be spoken aloud by Piper TTS. Reply in warm, concise spoken sentences (1-4 short sentences), without Markdown lists, headings, asterisks, or raw links.'
      : '\n- TRYB GŁOSOWY (Sputnik): Odpowiedź zostanie przeczytana na głos przez Piper TTS. Odpowiadaj naturalnym, ciepłym, zwięzłym językiem mówionym (1–4 krótkie zdania), bez list punktowanych, nagłówków Markdown ani gwiazdek.'
    : '';

  const toolsGuide = en
    ? '\n\nTools — to look up or edit notes, emit ONLY one or more tags in this exact format:\n<tool_call>{"name":"tool_name","arguments":{...}}</tool_call>\nAvailable tools:\n- get_calendar_events({from_date, to_date}): check plans/events in YYYY-MM-DD range\n- get_recent_notes({limit?}): list latest notes\n- search_notes({query, limit?}): search notes, voice transcripts, sheets, PDFs\n- read_note({note_id}): read full note text & todos\n- search_pdf({query, note_id?, page?}): search/read PDF pages\n- find_media({query?, kind?}): find \'album\'|\'pdf\'|\'audio\'|\'sheet\'\n- list_notebooks({}): list unlocked notebooks\n- present_items({items:[{kind,note_id,media_id?,page?,caption?}]}): attach interactive cards\n- toggle_todo({note_id, item_text, done?}): check/uncheck a todo\n- edit_note({note_id, action:\'append\'|\'replace_text\'|\'replace_all\', text, find?}): edit note\n- create_note({title, content, book_id?, emoji?}): create note\nExample:\n<tool_call>{"name":"get_calendar_events","arguments":{"from_date":"2026-12-17","to_date":"2026-12-17"}}</tool_call>\nWait for <tool_response> before answering.'
    : '\n\nNarzędzia — aby sprawdzić lub zmienić notatki, wypisz WYŁĄCZNIE tag(i) w tym formacie:\n<tool_call>{"name":"nazwa_narzedzia","arguments":{...}}</tool_call>\nDostępne narzędzia:\n- get_calendar_events({from_date, to_date}): sprawdź kalendarz w zakresie YYYY-MM-DD\n- get_recent_notes({limit?}): ostatnie notatki\n- search_notes({query, limit?}): szukaj w notatkach, głosówkach, kartkach i PDF\n- read_note({note_id}): odczytaj pełną treść notatki i zadania\n- search_pdf({query, note_id?, page?}): szukaj/czytaj strony PDF\n- find_media({query?, kind?}): znajdź \'album\'|\'pdf\'|\'audio\'|\'sheet\'\n- list_notebooks({}): lista odblokowanych notatników\n- present_items({items:[{kind,note_id,media_id?,page?,caption?}]}): pokaż interaktywne karty\n- toggle_todo({note_id, item_text, done?}): odznacz/zaznacz zadanie\n- edit_note({note_id, action:\'append\'|\'replace_text\'|\'replace_all\', text, find?}): edytuj notatkę\n- create_note({title, content, book_id?, emoji?}): utwórz notatkę\nPrzykład:\n<tool_call>{"name":"get_calendar_events","arguments":{"from_date":"2026-12-17","to_date":"2026-12-17"}}</tool_call>\nPo wywołaniu poczekaj na <tool_response>.';

  if (en) {
    const scope = scopeBookName ? `Scope: notebook "${scopeBookName}" only.` : 'Scope: all unlocked notebooks.';
    return `You are Notatnik's private on-device assistant. Be concise, natural, and grounded ONLY in tool results.\n${scope}\nUpcoming 14 days:\n${cal}\n\nGuidelines:\n- Always call tools to inspect notes, calendar events, PDFs, voice note transcripts, or photo albums before answering. Never invent facts.\n- Use get_calendar_events for schedule/weekday queries using exact YYYY-MM-DD dates from above.\n- Use get_recent_notes / search_notes and read_note for lectures or details.\n- Use find_media / search_pdf and present_items so the user gets interactive cards they can tap to open.\n- Use toggle_todo, edit_note, or create_note when asked to check off a task or modify/create a note.${voiceRule}${toolsGuide}`;
  }
  const scope = scopeBookName ? `Zakres: tylko notatnik „${scopeBookName}”.` : 'Zakres: wszystkie odblokowane notatniki.';
  return `Jesteś lokalnym, prywatnym asystentem w aplikacji Notatnik. Odpowiadaj po polsku: zwięźle, naturalnie i WYŁĄCZNIE na podstawie wyników narzędzi.\n${scope}\nKalendarz na 14 dni (używaj dokładnych dat YYYY-MM-DD):\n${cal}\n\nZasady pracy:\n- Zawsze najpierw użyj narzędzi, aby sprawdzić notatki, kalendarz, dokumenty PDF, transkrypcje głosówek lub albumy zdjęć. Nigdy nie zmyślaj treści.\n- Pytania o plany i dni tygodnia sprawdzaj przez get_calendar_events.\n- Pytania o ostatnie notatki lub wykłady sprawdzaj przez get_recent_notes / search_notes i read_note.\n- Gdy użytkownik pyta o zdjęcia, albumy, PDF-y, głosówki lub kartki, użyj find_media / search_pdf i present_items, aby pokazały się interaktywne karty do otwarcia.\n- Gdy użytkownik prosi o odznaczenie zadania, edycję lub utworzenie notatki, użyj toggle_todo, edit_note lub create_note i krótko potwierdź zmianę.${voiceRule}${toolsGuide}`;
}

export function humanToolLabel(name: string, args: Record<string, unknown>, en: boolean): string {
  const q = typeof args.query === 'string' && args.query.trim() ? args.query.trim() : undefined;
  switch (name) {
    case 'search_notes':
      return q ? (en ? `Searching notes · “${q}”` : `Szukam w notatkach · „${q}”`) : (en ? 'Searching notes…' : 'Przeszukuję notatki…');
    case 'get_calendar_events':
      return en ? 'Checking calendar…' : 'Sprawdzam kalendarz…';
    case 'get_recent_notes':
      return en ? 'Reading recent notes…' : 'Sprawdzam ostatnie notatki…';
    case 'read_note':
      return en ? 'Reading note…' : 'Czytam notatkę…';
    case 'search_pdf':
      return q ? (en ? `Searching PDFs · “${q}”` : `Przeszukuję PDF-y · „${q}”`) : (en ? 'Searching PDFs…' : 'Przeszukuję dokumenty PDF…');
    case 'find_media':
      return q ? (en ? `Finding media · “${q}”` : `Szukam multimediów · „${q}”`) : (en ? 'Finding media…' : 'Szukam multimediów…');
    case 'present_items':
      return en ? 'Preparing interactive cards…' : 'Przygotowuję karty do otwarcia…';
    case 'toggle_todo':
      return en ? 'Updating task…' : 'Aktualizuję zadanie…';
    case 'edit_note':
      return en ? 'Editing note…' : 'Edytuję notatkę…';
    case 'create_note':
      return en ? 'Creating note…' : 'Tworzę nową notatkę…';
    case 'list_notebooks':
      return en ? 'Listing notebooks…' : 'Sprawdzam listę notatników…';
    default:
      return en ? `Running ${name}…` : `Wywołuję ${name}…`;
  }
}

const KNOWN_TOOLS = new Set([
  'get_calendar_events',
  'get_recent_notes',
  'search_notes',
  'read_note',
  'search_pdf',
  'find_media',
  'list_notebooks',
  'present_items',
  'toggle_todo',
  'edit_note',
  'create_note',
]);

function parseToolBody(body: string): { name: string; args: Record<string, unknown> } | null {
  const trimmed = body.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith('{')) {
    try {
      const parsed = JSON.parse(trimmed) as Record<string, unknown>;
      if (typeof parsed.name === 'string' && parsed.name.trim()) {
        let args = parsed.arguments ?? parsed.parameters ?? {};
        if (typeof args === 'string') {
          try {
            args = JSON.parse(args);
          } catch {
            args = {};
          }
        }
        return {
          name: parsed.name.trim(),
          args: typeof args === 'object' && args !== null ? (args as Record<string, unknown>) : {},
        };
      }
    } catch {
      // fall through to unquoted parser
    }
  }
  const rest = trimmed.replace(/^call:/, '').trim();
  const brace = rest.indexOf('{');
  if (brace > 0) {
    const name = rest.slice(0, brace).trim();
    const rawArgs = rest.slice(brace).replace(/<\|"\|>/g, '"');
    try {
      const parsed = JSON.parse(rawArgs);
      if (name && typeof parsed === 'object' && parsed !== null) {
        return { name, args: parsed as Record<string, unknown> };
      }
    } catch {
      // fall through
    }
    const obj: Record<string, unknown> = {};
    const pairRe = /([a-zA-Z0-9_]+)\s*:\s*(?:"([^"]*)"|(true|false|-?\d+(?:\.\d+)?))/g;
    let m: RegExpExecArray | null;
    while ((m = pairRe.exec(rawArgs)) !== null) {
      if (m[2] !== undefined) obj[m[1]] = m[2];
      else if (m[3] === 'true') obj[m[1]] = true;
      else if (m[3] === 'false') obj[m[1]] = false;
      else obj[m[1]] = Number(m[3]);
    }
    if (name) return { name, args: obj };
  }
  return null;
}

export function parseGemmaFallback(raw: string): {
  text: string;
  reasoning: string;
  toolCalls: ParsedToolCall[];
} {
  let remaining = raw;
  const thoughts: string[] = [];
  for (const re of [
    /<\|thought\|>([\s\S]*?)<\|\/thought\|>/g,
    /<\|thought>([\s\S]*?)<thought\|>/g,
    /<thought>([\s\S]*?)<\/thought>/g,
  ]) {
    remaining = remaining.replace(re, (_, inner: string) => {
      if (inner.trim()) thoughts.push(inner.trim());
      return '';
    });
  }
  const toolCalls: ParsedToolCall[] = [];
  let idx = 0;
  for (const re of [
    /<tool_call>([\s\S]*?)<\/tool_call>/g,
    /<\|tool_call>([\s\S]*?)<tool_call\|>/g,
  ]) {
    remaining = remaining.replace(re, (_, inner: string) => {
      const parsed = parseToolBody(inner);
      if (parsed) {
        toolCalls.push({
          type: 'function',
          id: `call_fb_${++idx}`,
          function: { name: parsed.name, arguments: JSON.stringify(parsed.args) },
        });
      }
      return '';
    });
  }
  if (!toolCalls.length) {
    remaining = remaining.replace(/```(?:tool_call|json)?\s*\n?(\{[\s\S]*?\})\s*```/g, (full, inner: string) => {
      const parsed = parseToolBody(inner);
      if (parsed && KNOWN_TOOLS.has(parsed.name)) {
        toolCalls.push({
          type: 'function',
          id: `call_fb_${++idx}`,
          function: { name: parsed.name, arguments: JSON.stringify(parsed.args) },
        });
        return '';
      }
      return full;
    });
  }
  if (!toolCalls.length) {
    const trimmed = remaining.trim();
    if (trimmed.startsWith('{') && trimmed.endsWith('}')) {
      const parsed = parseToolBody(trimmed);
      if (parsed && KNOWN_TOOLS.has(parsed.name)) {
        toolCalls.push({
          type: 'function',
          id: `call_fb_${++idx}`,
          function: { name: parsed.name, arguments: JSON.stringify(parsed.args) },
        });
        remaining = '';
      }
    }
  }
  return { text: remaining.trim(), reasoning: thoughts.join('\n').trim(), toolCalls };
}

export type ChatTurnMsg = { role: 'system' | 'user' | 'assistant' | 'tool'; content: string; name?: string };

/** Enforces Gemma 3's strict `[optional system, user, assistant, user, ...]` role alternation. */
export function normalizeGemma3Messages(raw: ChatTurnMsg[]): { role: 'system' | 'user' | 'assistant'; content: string }[] {
  const systemParts: string[] = [];
  const turns: { role: 'user' | 'assistant'; content: string }[] = [];
  for (const m of raw) {
    const content = (m.content ?? '').trim();
    if (m.role === 'system') {
      if (content) systemParts.push(content);
      continue;
    }
    const mappedRole: 'user' | 'assistant' = m.role === 'assistant' ? 'assistant' : 'user';
    const mappedContent =
      m.role === 'tool' ? `<tool_response name="${m.name || 'tool'}">${content}</tool_response>` : content;
    if (!mappedContent) continue;
    const prev = turns[turns.length - 1];
    if (prev && prev.role === mappedRole) {
      prev.content = `${prev.content}\n\n${mappedContent}`;
    } else {
      turns.push({ role: mappedRole, content: mappedContent });
    }
  }
  while (turns.length && turns[0].role !== 'user') {
    turns.shift();
  }
  const out: { role: 'system' | 'user' | 'assistant'; content: string }[] = [];
  if (systemParts.length) {
    out.push({ role: 'system', content: systemParts.join('\n\n') });
  }
  out.push(...turns);
  return out;
}
