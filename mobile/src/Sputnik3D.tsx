import { useEffect, useState } from 'react';
import { Pressable, View } from 'react-native';
import Svg, { Circle, Defs, Ellipse, G, Line, Path, Polygon, RadialGradient, Stop } from 'react-native-svg';

export type SputnikPhase = 'idle' | 'listening' | 'thinking' | 'speaking' | 'downloading';

type Vec3 = [number, number, number];

function rotX([x, y, z]: Vec3, a: number): Vec3 {
  const s = Math.sin(a), c = Math.cos(a);
  return [x, y * c - z * s, y * s + z * c];
}
function rotY([x, y, z]: Vec3, a: number): Vec3 {
  const s = Math.sin(a), c = Math.cos(a);
  return [x * c + z * s, y, -x * s + z * c];
}
function rotZ([x, y, z]: Vec3, a: number): Vec3 {
  const s = Math.sin(a), c = Math.cos(a);
  return [x * c - y * s, x * s + y * c, z];
}

function taperedRodPoints(x0: number, y0: number, x1: number, y1: number, r0: number, r1: number): string {
  const dx = x1 - x0;
  const dy = y1 - y0;
  const len = Math.hypot(dx, dy);
  if (len < 0.5) return '';
  const nx = -dy / len;
  const ny = dx / len;
  return [
    `${(x0 + nx * r0).toFixed(1)},${(y0 + ny * r0).toFixed(1)}`,
    `${(x1 + nx * r1).toFixed(1)},${(y1 + ny * r1).toFixed(1)}`,
    `${(x1 - nx * r1).toFixed(1)},${(y1 - ny * r1).toFixed(1)}`,
    `${(x0 - nx * r0).toFixed(1)},${(y0 - ny * r0).toFixed(1)}`,
  ].join(' ');
}

/** Minimalist geometric Sputnik icon for the AI Chat composer button. */
export function SputnikIcon({ size = 20, color }: { size?: number; color: string }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24">
      <Line x1="12.6" y1="11.4" x2="3.2" y2="16.4" stroke={color} strokeWidth="1.7" strokeLinecap="round" />
      <Line x1="13.2" y1="12.2" x2="5.4" y2="20.4" stroke={color} strokeWidth="1.7" strokeLinecap="round" />
      <Line x1="14.4" y1="12.6" x2="10.2" y2="21.2" stroke={color} strokeWidth="1.55" strokeLinecap="round" />
      <Line x1="12.0" y1="10.2" x2="2.6" y2="11.6" stroke={color} strokeWidth="1.55" strokeLinecap="round" />
      <Circle cx="15.2" cy="8.8" r="4.6" fill={color} />
      <Circle cx="15.2" cy="8.8" r="6.3" fill="none" stroke={color} strokeOpacity="0.32" strokeWidth="1.1" />
    </Svg>
  );
}

/** Real-time 60fps 3D Ceramic White Sputnik sculpture with soft floating shadow and depth-sorted antennas. */
export function Sputnik3D({
  phase,
  level = 0,
  dark = false,
  downloadProgress,
  reducedMotion = false,
  size = 260,
  onPress,
  accent,
}: {
  phase: SputnikPhase;
  level?: number;
  dark?: boolean;
  downloadProgress?: number;
  reducedMotion?: boolean;
  size?: number;
  onPress?: () => void;
  accent?: string;
}) {
  const [time, setTime] = useState(0);

  useEffect(() => {
    if (reducedMotion) return;
    let raf = 0;
    const start = Date.now();
    const tick = () => {
      setTime((Date.now() - start) / 1000);
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [reducedMotion]);

  const clampedLevel = Math.max(0, Math.min(1, level));
  const w = size;
  const h = Math.round(size * 0.92);
  const cx = w * 0.5;
  const cy = h * 0.43;
  const baseR = size * 0.21;

  const speed = phase === 'thinking' ? 1.55 : phase === 'speaking' ? 0.78 : phase === 'listening' ? 0.65 : 0.42;
  const bob = reducedMotion
    ? 0
    : Math.sin(time * 1.35) * 6.5 + (phase === 'speaking' ? Math.sin(time * 5.2) * clampedLevel * 3.0 : 0);
  const sy = cy + bob;
  const breathe =
    phase === 'speaking'
      ? 1 + clampedLevel * 0.048
      : phase === 'listening'
        ? 1 + clampedLevel * 0.032
        : 1 + Math.sin(time * 1.4) * 0.008;
  const r = baseR * breathe;

  const yaw = -0.58 + (phase === 'thinking' ? time * speed : Math.sin(time * speed) * 0.34 + time * 0.14);
  const pitch =
    0.24 +
    (phase === 'listening'
      ? -0.1 - clampedLevel * 0.08
      : phase === 'speaking'
        ? Math.sin(time * 3.1) * 0.06 * (0.4 + clampedLevel)
        : Math.cos(time * 0.72) * 0.09);
  const roll = -0.44 + Math.sin(time * 0.51) * 0.06;

  const transform = (v: Vec3): Vec3 => rotZ(rotY(rotX(v, pitch), yaw), roll);
  const focal = r * 5.4;
  const project = ([x, y, z]: Vec3) => {
    const p = focal / (focal - z);
    return { x: cx + x * p, y: sy + y * p, p, z };
  };

  // Floating studio contact shadow directly below Sputnik
  const shadowY = cy + baseR * 1.62;
  const alt = 1 - Math.max(-0.18, Math.min(0.18, bob / 48));
  const shadowRx = baseR * 0.96 * alt;
  const shadowRy = baseR * 0.22 * alt;

  // 4 iconic swept-back 3D Sputnik antennas
  const sweep = (35 * Math.PI) / 180;
  const antLen = r * 2.26;
  const vibe = phase === 'listening' || phase === 'speaking' ? clampedLevel * 0.045 : 0;
  const antennas = [0, 1, 2, 3].map(idx => {
    const phi = idx * (Math.PI / 2) + Math.PI / 4;
    const micro = Math.sin(time * 16 + idx * 1.7) * vibe;
    const baseLocal: Vec3 = [-0.42 * r * 0.96, Math.cos(phi) * 0.907 * r * 0.96, Math.sin(phi) * 0.907 * r * 0.96];
    const tipLocal: Vec3 = [
      baseLocal[0] - Math.cos(sweep) * antLen,
      baseLocal[1] + Math.cos(phi) * (Math.sin(sweep) + micro) * antLen,
      baseLocal[2] + Math.sin(phi) * (Math.sin(sweep) + micro) * antLen,
    ];
    const base = transform(baseLocal);
    const tip = transform(tipLocal);
    return {
      idx,
      base: project(base),
      tip: project(tip),
      avgZ: (base[2] + tip[2]) * 0.5,
      baseZ: base[2],
      tipZ: tip[2],
    };
  }).sort((a, b) => a.avgZ - b.avgZ);

  const behind = antennas.filter(a => a.baseZ < 0 && a.tipZ <= 0);
  const front = antennas.filter(a => !(a.baseZ < 0 && a.tipZ <= 0));

  // Front-hemisphere 3D equatorial joining seam path
  const seamSteps = 60;
  let seamPath = '';
  let seamLightPath = '';
  let penDown = false;
  for (let i = 0; i <= seamSteps; i++) {
    const a = (i / seamSteps) * Math.PI * 2;
    const v = transform([0, Math.cos(a) * r * 1.002, Math.sin(a) * r * 1.002]);
    if (v[2] >= -r * 0.03) {
      const pt = project(v);
      const cmd = penDown ? 'L' : 'M';
      seamPath += `${cmd}${pt.x.toFixed(1)},${pt.y.toFixed(1)} `;
      seamLightPath += `${cmd}${(pt.x - 0.9).toFixed(1)},${(pt.y - 0.9).toFixed(1)} `;
      penDown = true;
    } else {
      penDown = false;
    }
  }

  // Thinking orbital hairline path
  let orbitPath = '';
  let beacon = { x: cx, y: sy };
  if (phase === 'thinking') {
    const steps = 56;
    for (let i = 0; i <= steps; i++) {
      const a = (i / steps) * Math.PI * 2;
      const p = rotZ(rotY(rotX([Math.cos(a) * r * 1.56, 0, Math.sin(a) * r * 1.56], 1.18), time * 0.7), -0.28);
      const pt = project(p);
      orbitPath += `${i === 0 ? 'M' : 'L'}${pt.x.toFixed(1)},${pt.y.toFixed(1)} `;
    }
    const ba = time * 2.3;
    const bp = rotZ(rotY(rotX([Math.cos(ba) * r * 1.56, 0, Math.sin(ba) * r * 1.56], 1.18), time * 0.7), -0.28);
    beacon = project(bp);
  }

  // Download progress arc
  let dlArc = '';
  if (phase === 'downloading' && downloadProgress !== undefined) {
    const pct = Math.max(2, Math.min(100, downloadProgress)) / 100;
    const segs = 40;
    const rr = r * 1.48;
    for (let i = 0; i <= segs; i++) {
      const a = -Math.PI / 2 + pct * Math.PI * 2 * (i / segs);
      dlArc += `${i === 0 ? 'M' : 'L'}${(cx + Math.cos(a) * rr).toFixed(1)},${(sy + Math.sin(a) * rr).toFixed(1)} `;
    }
  }

  const ceramic = (base: string, mix = 0.36) => {
    if (!accent || !/^#[0-9a-f]{6}$/i.test(accent) || !/^#[0-9a-f]{6}$/i.test(base)) return base;
    const a = Number.parseInt(base.slice(1), 16);
    const b = Number.parseInt(accent.slice(1), 16);
    const channel = (shift: number) => Math.round(((a >> shift) & 255) * (1 - mix) + ((b >> shift) & 255) * mix);
    return `rgb(${channel(16)},${channel(8)},${channel(0)})`;
  };

  const renderAntenna = (a: (typeof antennas)[number]) => {
    const depthT = Math.max(0, Math.min(1, a.avgZ / (r * 2) + 0.5));
    const shade = Math.round((dark ? 186 : 198) + depthT * (dark ? 62 : 48));
    const hex = (value: number) => value.toString(16).padStart(2, '0');
    const rodColor = `#${hex(shade)}${hex(shade)}${hex(Math.min(255, shade + 4))}`;
    const shadowPts = taperedRodPoints(
      a.base.x,
      a.base.y + 1.2,
      a.tip.x,
      a.tip.y + 1.0,
      Math.max(1.8, 2.85 * a.base.p),
      Math.max(0.65, 0.95 * a.tip.p),
    );
    const rodPts = taperedRodPoints(
      a.base.x,
      a.base.y,
      a.tip.x,
      a.tip.y,
      Math.max(1.5, 2.25 * a.base.p),
      Math.max(0.5, 0.68 * a.tip.p),
    );
    return (
      <G key={a.idx}>
        {!!shadowPts && <Polygon points={shadowPts} fill={dark ? 'rgba(5,5,8,0.32)' : 'rgba(105,105,118,0.22)'} />}
        {!!rodPts && <Polygon points={rodPts} fill={accent ? ceramic(rodColor, 0.28) : rodColor} />}
        {a.baseZ > -r * 0.15 && (
          <>
            <Circle cx={a.base.x} cy={a.base.y} r={4.1 * a.base.p} fill={dark ? '#d2d3d9' : '#d8d9e0'} />
            <Circle cx={a.base.x - 0.8} cy={a.base.y - 0.8} r={2.3 * a.base.p} fill="#ffffff" opacity={0.92} />
          </>
        )}
        <Circle cx={a.tip.x} cy={a.tip.y} r={Math.max(0.85, 1.15 * a.tip.p)} fill="#ffffff" opacity={0.95} />
      </G>
    );
  };

  const art = <View accessible={false} style={{ width: w, height: h }}>
        <Svg width={w} height={h} viewBox={`0 0 ${w} ${h}`}>
          <Defs>
            {/* Pure ceramic studio sphere gradient */}
            <RadialGradient id="ceramicBall" cx="35%" cy="32%" rx="68%" ry="68%" fx="33%" fy="30%">
              <Stop offset="0%" stopColor="#ffffff" stopOpacity="1" />
              <Stop offset="42%" stopColor={ceramic(dark ? '#f3f4f7' : '#fafbfd', 0.19)} stopOpacity="1" />
              <Stop offset="78%" stopColor={ceramic(dark ? '#d7dae2' : '#e4e6ec')} stopOpacity="1" />
              <Stop offset="100%" stopColor={ceramic(dark ? '#b2b6c2' : '#cbd0da', 0.56)} stopOpacity="1" />
            </RadialGradient>
            {/* Soft feathered studio contact shadow */}
            <RadialGradient id="groundShadow" cx="50%" cy="50%" rx="50%" ry="50%">
              <Stop offset="0%" stopColor={dark ? '#000000' : '#181922'} stopOpacity={dark ? '0.46' : '0.15'} />
              <Stop offset="55%" stopColor={dark ? '#000000' : '#181922'} stopOpacity={dark ? '0.20' : '0.06'} />
              <Stop offset="100%" stopColor={dark ? '#000000' : '#181922'} stopOpacity="0" />
            </RadialGradient>
            {/* Subtle outer ceramic ambient halo */}
            <RadialGradient id="sphereHalo" cx="52%" cy="54%" rx="50%" ry="50%">
              <Stop offset="76%" stopColor={dark ? '#ffffff' : '#1f2029'} stopOpacity={dark ? '0.09' : '0.09'} />
              <Stop offset="100%" stopColor={dark ? '#ffffff' : '#1f2029'} stopOpacity="0" />
            </RadialGradient>
          </Defs>

          {/* 1. Floating studio ground shadow */}
          <Ellipse cx={cx + 3} cy={shadowY} rx={shadowRx * 1.25} ry={shadowRy * 1.25} fill="url(#groundShadow)" />

          {/* 2. Voice-reactive acoustic aura / thinking orbit / download progress */}
          {(phase === 'listening' || phase === 'speaking') &&
            [0, 1, 2].map(i => {
              const frac = ((time * (phase === 'listening' ? 0.65 : 0.85) + i / 3) % 1 + 1) % 1;
              const rx = r * (1.2 + frac * (0.85 + clampedLevel * 0.55));
              const op = Math.pow(1 - frac, 1.7) * (0.08 + clampedLevel * 0.22);
              return (
                <Ellipse
                  key={i}
                  cx={cx}
                  cy={sy}
                  rx={rx}
                  ry={rx * 0.92}
                  fill="none"
                  stroke={dark ? '#ffffff' : '#202024'}
                  strokeOpacity={op}
                  strokeWidth={1.15}
                />
              );
            })}
          {phase === 'thinking' && !!orbitPath && (
            <>
              <Path
                d={orbitPath}
                fill="none"
                stroke={dark ? '#ffffff' : '#242428'}
                strokeOpacity={dark ? 0.2 : 0.14}
                strokeWidth={1.2}
              />
              <Circle cx={beacon.x} cy={beacon.y} r={3.2} fill={dark ? '#ffffff' : '#202024'} fillOpacity={0.72} />
            </>
          )}
          {phase === 'downloading' && (
            <>
              <Circle
                cx={cx}
                cy={sy}
                r={r * 1.48}
                fill="none"
                stroke={dark ? '#ffffff' : '#202024'}
                strokeOpacity={0.1}
                strokeWidth={1.6}
              />
              {!!dlArc && (
                <Path
                  d={dlArc}
                  fill="none"
                  stroke={dark ? '#ffffff' : '#202024'}
                  strokeOpacity={0.72}
                  strokeWidth={2.2}
                  strokeLinecap="round"
                />
              )}
            </>
          )}

          {/* 3. Rear depth-sorted antennas */}
          {behind.map(renderAntenna)}

          {/* 4. Sculptural ceramic white sphere */}
          <Circle cx={cx + 2} cy={sy + 3} r={r * 1.15} fill="url(#sphereHalo)" />
          <Circle cx={cx} cy={sy} r={r} fill="url(#ceramicBall)" />
          {/* Soft underside bounce & top-left satin specular sheen */}
          <Ellipse cx={cx + r * 0.24} cy={sy + r * 0.36} rx={r * 0.52} ry={r * 0.3} fill="#ffffff" fillOpacity={dark ? 0.14 : 0.28} />
          <Ellipse cx={cx - r * 0.30} cy={sy - r * 0.32} rx={r * 0.23} ry={r * 0.16} fill="#ffffff" fillOpacity={0.86} />

          {/* 5. 3D Equatorial structural seam */}
          {!!seamPath && (
            <>
              <Path d={seamPath} fill="none" stroke={dark ? '#6b6f7a' : '#9c9fa8'} strokeOpacity={0.38} strokeWidth={1.3} />
              <Path d={seamLightPath} fill="none" stroke="#ffffff" strokeOpacity={0.72} strokeWidth={0.9} />
            </>
          )}
          {/* Crisp ceramic contour hairline */}
          <Circle
            cx={cx}
            cy={sy}
            r={r}
            fill="none"
            stroke={dark ? '#ffffff' : '#8e929c'}
            strokeOpacity={dark ? 0.24 : 0.28}
            strokeWidth={1}
          />

          {/* 6. Foreground depth-sorted antennas */}
          {front.map(renderAntenna)}
        </Svg>
  </View>;
  return onPress ? <Pressable onPress={onPress} accessibilityRole="button" accessibilityLabel="Sputnik"
    style={({ pressed }) => ({ opacity: pressed ? 0.94 : 1 })}>{art}</Pressable> : art;
}
