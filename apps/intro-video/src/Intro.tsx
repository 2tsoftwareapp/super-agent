import { CUES } from "./cues";
import {
  AbsoluteFill, Easing, Html5Audio, Img, interpolate, Sequence, spring, staticFile, useCurrentFrame, useVideoConfig,
} from "remotion";

/* ---------- design tokens (match the app) ---------- */
const BG = "#0d0f12";
const PANEL = "#15181d";
const LINE = "#2a2f3a";
const INK = "#eceff4";
const MUTED = "#8b93a3";
const ACCENT = "#7c8aff";
const OK = "#3fd08a";
const DANGER = "#ff6b7a";
const FONT = `-apple-system, "SF Pro Display", Inter, system-ui, sans-serif`;
const MONO = `"SF Mono", ui-monospace, Menlo, monospace`;

/* ---------- timeline: 100 BPM => 1 bar = 72 frames; every cut lands on a bar line ---------- */
const BAR = 72;
export const INTRO_DURATION = BAR * 15;
const T = { hook: 0, pipeline: BAR * 3, shot1: BAR * 5, shot2: BAR * 7, shot3: BAR * 9, shot4: BAR * 11, outro: BAR * 13 };

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const ease = Easing.bezier(0.22, 1, 0.36, 1);
const prog = (f: number, a: number, b: number) => interpolate(f, [a, b], [0, 1], { ...clamp, easing: ease });

/* ---------- audio helpers ---------- */
const Sfx = ({ at, src, volume = 0.6 }: { at: number; src: string; volume?: number }) => (
  <Sequence from={at} layout="none">
    <Html5Audio src={staticFile(`audio/${src}.wav`)} volume={volume} />
  </Sequence>
);

/* ---------- shared building blocks ---------- */
const Logo = ({ size }: { size: number }) => (
  <svg width={size} height={size} viewBox="0 0 24 24" fill="none">
    <rect width="24" height="24" rx="6.5" fill="#181b21" stroke={LINE} strokeWidth="0.4" />
    <path d="M7.6 8.4 12 12l-4.4 3.6" stroke={INK} strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round" />
    <path d="M13.6 15.9h3.2" stroke={ACCENT} strokeWidth="2.1" strokeLinecap="round" />
  </svg>
);

const Background = () => {
  const f = useCurrentFrame();
  const drift = f * 0.35;
  return (
    <AbsoluteFill style={{ background: BG, overflow: "hidden" }}>
      <div
        style={{
          position: "absolute", inset: -80,
          backgroundImage: `linear-gradient(${LINE}55 1px, transparent 1px), linear-gradient(90deg, ${LINE}55 1px, transparent 1px)`,
          backgroundSize: "80px 80px", backgroundPosition: `${drift}px ${drift * 0.6}px`,
          maskImage: "radial-gradient(ellipse 70% 60% at 55% 45%, #000 20%, transparent 75%)",
          WebkitMaskImage: "radial-gradient(ellipse 70% 60% at 55% 45%, #000 20%, transparent 75%)",
        }}
      />
      <div style={{ position: "absolute", width: 900, height: 900, borderRadius: "50%", left: 1100 + Math.sin(f / 70) * 80, top: -300 + Math.cos(f / 90) * 60, background: `radial-gradient(circle, ${ACCENT}38, transparent 65%)` }} />
      <div style={{ position: "absolute", width: 700, height: 700, borderRadius: "50%", left: -200 + Math.cos(f / 80) * 70, top: 650, background: "radial-gradient(circle, #3fd08a1c, transparent 65%)" }} />
    </AbsoluteFill>
  );
};

/** Words that spring in one by one (kinetic typography). */
const Words = ({ text, start = 0, stagger = 5, size, color = INK, weight = 700, special }: {
  text: string; start?: number; stagger?: number; size: number; color?: string; weight?: number; special?: Record<string, React.CSSProperties>;
}) => {
  const f = useCurrentFrame();
  const { fps } = useVideoConfig();
  return (
    <div style={{ display: "flex", flexWrap: "wrap", justifyContent: "center", gap: `0 ${size * 0.28}px`, fontSize: size, fontWeight: weight, color, letterSpacing: -size * 0.025, lineHeight: 1.1 }}>
      {text.split(" ").map((w, i) => {
        const p = spring({ frame: f - start - i * stagger, fps, config: { damping: 15, stiffness: 160 } });
        const key = w.replace(/[^\w]/g, "").toLowerCase();
        return (
          <span key={i} style={{ display: "inline-block", opacity: p, transform: `translateY(${(1 - p) * 40}px) scale(${0.9 + 0.1 * p})`, filter: `blur(${(1 - p) * 8}px)`, ...(special?.[key] ?? {}) }}>
            {w}
          </span>
        );
      })}
    </div>
  );
};

const Caption = ({ text, at = 14 }: { text: string; at?: number }) => {
  const f = useCurrentFrame();
  const p = prog(f, at, at + 14);
  return (
    <div style={{ position: "absolute", left: 0, right: 0, bottom: 46, display: "flex", justifyContent: "center", opacity: p, transform: `translateY(${(1 - p) * 16}px)` }}>
      <div style={{ padding: "14px 30px", borderRadius: 999, background: "#0d0f12cc", border: `1px solid ${LINE}`, color: INK, fontSize: 30, fontFamily: FONT, backdropFilter: "blur(8px)" }}>{text}</div>
    </div>
  );
};

/** Scene wrapper: fades in/out around the bar line so scenes overlap by a few frames. */
const SceneFade = ({ dur, children }: { dur: number; children: React.ReactNode }) => {
  const f = useCurrentFrame();
  const o = interpolate(f, [0, 8, dur - 8, dur], [0, 1, 1, 0], clamp);
  const blur = interpolate(f, [0, 8, dur - 8, dur], [10, 0, 0, 10], clamp);
  return <AbsoluteFill style={{ opacity: o, filter: `blur(${blur}px)`, fontFamily: FONT }}>{children}</AbsoluteFill>;
};

/* ---------- scene 1: hook ---------- */
const Hook = () => {
  const f = useCurrentFrame();
  const { fps } = useVideoConfig();
  const lines = interpolate(f, [128, 142], [1, 0], clamp);
  const logo = spring({ frame: f - 150, fps, config: { damping: 12 } });
  const title = prog(f, 158, 180);
  const tagline = "spec-native AI for your codebase";
  const typed = Math.floor(interpolate(f, [176, 176 + tagline.length * 1.4], [0, tagline.length], clamp));
  const shake = f > 80 && f < 100 ? Math.sin(f * 2.4) * 3 : 0;
  return (
    <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", fontFamily: FONT }}>
      <div style={{ position: "absolute", opacity: lines, display: "flex", flexDirection: "column", gap: 34, alignItems: "center" }}>
        <Words text="AI agents write code fast." size={92} stagger={5} />
        <div style={{ transform: `translateX(${shake}px)` }}>
          <Words text="But without a spec, they drift." size={92} start={72} stagger={5} color={MUTED} special={{ drift: { color: DANGER, textDecoration: "line-through", textDecorationThickness: 6 } }} />
        </div>
      </div>
      <div style={{ position: "absolute", display: "flex", flexDirection: "column", alignItems: "center" }}>
        <div style={{ opacity: logo, transform: `scale(${0.5 + 0.5 * logo}) rotate(${(1 - logo) * -12}deg)` }}><Logo size={160} /></div>
        <div style={{ marginTop: 34, fontSize: 112, fontWeight: 700, color: INK, letterSpacing: -3, opacity: title, transform: `translateY(${(1 - title) * 30}px)` }}>Super Agent</div>
        <div style={{ marginTop: 16, fontSize: 38, color: MUTED, fontFamily: MONO, height: 50, opacity: title }}>
          <span style={{ color: ACCENT }}>›</span> {tagline.slice(0, typed)}<span style={{ opacity: Math.floor(f / 12) % 2 ? 0 : 1 }}>▍</span>
        </div>
      </div>
    </AbsoluteFill>
  );
};

/* ---------- scene 2: typed slash command -> pipeline lights up ---------- */
const STEPS = [
  { name: "Specify", file: "spec.md" },
  { name: "Plan", file: "plan.md" },
  { name: "Tasks", file: "tasks.md" },
  { name: "Implement", file: "your code" },
];
const Pipeline = () => {
  const f = useCurrentFrame();
  const cmd = "/speckit.specify Live PR review for teams";
  const start = 12;
  const typed = Math.floor(interpolate(f, [start, start + cmd.length * 1.3], [0, cmd.length], clamp));
  const sent = f >= 62;
  const box = prog(f, 0, 18);
  return (
    <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", fontFamily: FONT }}>
      <div style={{ opacity: box, transform: `translateY(${(1 - box) * 40}px)`, width: 1180, borderRadius: 22, background: PANEL, border: `1px solid ${sent ? ACCENT : LINE}`, padding: "28px 34px", boxShadow: `0 30px 90px rgba(0,0,0,.55), 0 0 ${sent ? 40 : 0}px ${ACCENT}33` }}>
        <div style={{ fontFamily: MONO, fontSize: 38, color: INK, minHeight: 56 }}>
          <span style={{ color: ACCENT }}>/speckit.specify</span>
          <span>{cmd.slice("/speckit.specify".length, typed)}</span>
          {!sent && <span style={{ opacity: Math.floor(f / 10) % 2 ? 0 : 1 }}>▍</span>}
        </div>
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginTop: 18 }}>
          <span style={{ color: MUTED, fontSize: 24 }}>Claude Code · plan mode</span>
          <div style={{ width: 54, height: 54, borderRadius: 14, background: sent ? ACCENT : "#2a2f3a", display: "grid", placeItems: "center", color: "#fff", fontSize: 30, transform: `scale(${sent && f < 70 ? 0.9 : 1})` }}>↑</div>
        </div>
      </div>
      <div style={{ display: "flex", gap: 26, marginTop: 70 }}>
        {STEPS.map((s, i) => {
          const at = 78 + i * 15;
          const p = spring({ frame: f - at, fps: 30, config: { damping: 13 } });
          const on = f >= at + 6;
          return (
            <div key={s.name} style={{ display: "flex", alignItems: "center", gap: 26 }}>
              <div style={{ width: 250, padding: "22px 24px", borderRadius: 18, background: PANEL, border: `1px solid ${on ? OK : LINE}`, opacity: p, transform: `translateY(${(1 - p) * 30}px) scale(${0.9 + 0.1 * p})`, boxShadow: on ? `0 0 34px ${OK}30` : "none" }}>
                <div style={{ display: "flex", alignItems: "center", gap: 12, fontSize: 32, fontWeight: 600, color: INK }}>
                  <span style={{ width: 28, height: 28, borderRadius: 99, background: on ? OK : LINE, display: "grid", placeItems: "center", color: BG, fontSize: 18 }}>{on ? "✓" : ""}</span>{s.name}
                </div>
                <div style={{ marginTop: 10, fontFamily: MONO, fontSize: 22, color: MUTED }}>→ {s.file}</div>
              </div>
              {i < STEPS.length - 1 && <span style={{ color: LINE, fontSize: 36, opacity: p }}>→</span>}
            </div>
          );
        })}
      </div>
      <Caption text="Spec Kit workflow, built in — each step gated and saved to your repo" at={30} />
    </AbsoluteFill>
  );
};

/* ---------- screenshot scenes: framed window, zoom to a focus point, optional cursor click ---------- */
const IMG_W = 1440, IMG_H = 900;
const WIN_W = 1180;
const SC = WIN_W / IMG_W;
const WIN_H = IMG_H * SC;

type Shot = {
  file: string; kicker: string; title: string; sub: string; caption: string;
  focus: { x: number; y: number; zoom: number };
  cursor?: { from: [number, number]; to: [number, number]; clickAt: number };
  ring?: { x: number; y: number; w: number; h: number };
};

const ShotView = ({ s, localFrame, dur }: { s: Shot; localFrame: number; dur: number }) => {
  const f = localFrame;
  const { fps } = useVideoConfig();
  const enter = spring({ frame: f, fps, config: { damping: 20 } });
  const z = interpolate(f, [18, 62], [1, s.focus.zoom], { ...clamp, easing: ease });
  const slow = interpolate(f, [0, dur], [0, 1]);
  const zz = z * (1 + slow * 0.025);
  // translate so the focus point sits at the window centre (clamped inside the image)
  const fx = s.focus.x * SC, fy = s.focus.y * SC;
  const tx = Math.min(0, Math.max(WIN_W - WIN_W * zz, WIN_W / 2 - fx * zz));
  const ty = Math.min(0, Math.max(WIN_H - WIN_H * zz, WIN_H / 2 - fy * zz));
  const tp = prog(f, 18, 62);
  const px = interpolate(tp, [0, 1], [0, tx]);
  const py = interpolate(tp, [0, 1], [0, ty]);

  let cursor: React.ReactNode = null;
  if (s.cursor) {
    const c = s.cursor;
    const m = interpolate(f, [34, c.clickAt - 4], [0, 1], { ...clamp, easing: Easing.inOut(Easing.cubic) });
    const cx = c.from[0] + (c.to[0] - c.from[0]) * m, cy = c.from[1] + (c.to[1] - c.from[1]) * m;
    const press = f >= c.clickAt && f < c.clickAt + 6 ? 0.82 : 1;
    const ringP = prog(f, c.clickAt, c.clickAt + 18);
    cursor = (
      <>
        {f >= c.clickAt && <div style={{ position: "absolute", left: c.to[0] * SC - 30 / zz, top: c.to[1] * SC - 30 / zz, width: 60 / zz, height: 60 / zz, borderRadius: 99, border: `${3 / zz}px solid ${ACCENT}`, opacity: 1 - ringP, transform: `scale(${0.4 + ringP * 1.4})` }} />}
        <svg width={34 / zz} height={34 / zz} viewBox="0 0 24 24" style={{ position: "absolute", left: cx * SC, top: cy * SC, transform: `scale(${press})`, filter: "drop-shadow(0 3px 6px rgba(0,0,0,.6))" }}>
          <path d="M5 3l14 8-6 2 4 7-3 1.5-4-7-5 4z" fill="#fff" stroke="#111" strokeWidth="1.2" strokeLinejoin="round" />
        </svg>
      </>
    );
  }

  return (
    <div style={{ position: "absolute", right: 70, top: (1080 - WIN_H - 44) / 2 - 24, width: WIN_W, borderRadius: 20, overflow: "hidden", background: PANEL, boxShadow: "0 50px 140px rgba(0,0,0,.7), 0 0 0 1px #2a2f3a", transform: `translateX(${(1 - enter) * 160}px) rotateY(${(1 - enter) * -8}deg)`, opacity: enter }}>
      <div style={{ height: 44, background: "#1a1d23", display: "flex", alignItems: "center", gap: 9, padding: "0 16px", borderBottom: `1px solid ${LINE}` }}>
        {["#ff5f57", "#febc2e", "#28c840"].map((c) => <span key={c} style={{ width: 13, height: 13, borderRadius: 9, background: c }} />)}
        <span style={{ marginLeft: 14, color: MUTED, fontSize: 17, fontFamily: MONO }}>Super Agent</span>
      </div>
      <div style={{ width: WIN_W, height: WIN_H, position: "relative", overflow: "hidden" }}>
        <div style={{ position: "absolute", left: 0, top: 0, width: WIN_W, height: WIN_H, transformOrigin: "0 0", transform: `translate(${px}px, ${py}px) scale(${zz})` }}>
          <Img src={staticFile(`shots/${s.file}`)} style={{ width: WIN_W, height: WIN_H, display: "block" }} />
          {s.ring && (() => {
            const rp = prog(f, 56, 78);
            const pulse = 1 + 0.06 * Math.sin(f / 5);
            return <div style={{ position: "absolute", left: (s.ring.x - s.ring.w / 2) * SC, top: (s.ring.y - s.ring.h / 2) * SC, width: s.ring.w * SC, height: s.ring.h * SC, borderRadius: 18, border: `${3 / zz}px solid ${ACCENT}`, boxShadow: `0 0 30px ${ACCENT}66`, opacity: rp, transform: `scale(${pulse})` }} />;
          })()}
          {cursor}
        </div>
      </div>
    </div>
  );
};

const ShotScene = ({ s, dur }: { s: Shot; dur: number }) => {
  const f = useCurrentFrame();
  const k = prog(f, 4, 24), t = prog(f, 10, 34), sub = prog(f, 22, 46);
  return (
    <SceneFade dur={dur}>
      <div style={{ position: "absolute", left: 100, top: 0, bottom: 0, width: 560, display: "flex", flexDirection: "column", justifyContent: "center" }}>
        <div style={{ color: ACCENT, fontFamily: MONO, fontSize: 27, letterSpacing: 3, textTransform: "uppercase", opacity: k, transform: `translateX(${(1 - k) * -30}px)` }}>{s.kicker}</div>
        <div style={{ color: INK, fontSize: 64, fontWeight: 700, lineHeight: 1.06, letterSpacing: -2, marginTop: 20, opacity: t, transform: `translateX(${(1 - t) * -40}px)` }}>{s.title}</div>
        <div style={{ color: MUTED, fontSize: 31, lineHeight: 1.42, marginTop: 26, opacity: sub, transform: `translateX(${(1 - sub) * -30}px)` }}>{s.sub}</div>
      </div>
      <ShotView s={s} localFrame={f} dur={dur} />
      <Caption text={s.caption} at={30} />
    </SceneFade>
  );
};

const SHOT_DUR = BAR * 2;
const SHOTS: Shot[] = [
  { file: "02-slash-command-menu.png", kicker: "One thread", title: "Chat and Spec Kit, together", sub: "Talk freely, or run /speckit.* steps in the same conversation.", caption: "Every Spec Kit step is one slash away", focus: { x: 660, y: 560, zoom: 1.7 }, ring: { x: 660, y: 598, w: 670, h: 270 } },
  { file: "04-approval-chooser.png", kicker: "In control", title: "Approve what the agent does", sub: "Permission prompts from any ACP agent, answered inline.", caption: "You stay in control of every tool call", focus: { x: 640, y: 380, zoom: 1.85 }, cursor: { from: [980, 600], to: [606, 363], clickAt: 92 } },
  { file: "05-inspector-diff.png", kicker: "Transparent", title: "See every change", sub: "Live diff, checks and spec drift beside the chat.", caption: "Diff, checks and spec drift — right next to the conversation", focus: { x: 1230, y: 280, zoom: 1.85 }, ring: { x: 1230, y: 268, w: 395, h: 315 } },
];

/** Last shot scene shows two screens back to back (reviews, then knowledge). */
const ReviewKnowledge = ({ dur }: { dur: number }) => {
  const half = BAR;
  const a: Shot = { file: "08-reviews-view.png", kicker: "Team-ready", title: "Review pull requests", sub: "ACP reviewer, inline comments, sign-off and handoff notes.", caption: "Review PRs with a read-only ACP reviewer", focus: { x: 690, y: 400, zoom: 1.6 }, cursor: { from: [900, 700], to: [662, 872], clickAt: 52 } };
  const b: Shot = { file: "09-knowledge-view.png", kicker: "Remembers", title: "A knowledge graph of your project", sub: "Decisions and gotchas, promoted to the repo as markdown.", caption: "Project memory that follows your team", focus: { x: 690, y: 460, zoom: 1.75 }, ring: { x: 690, y: 510, w: 600, h: 310 } };
  return (
    <>
      <Sequence from={0} durationInFrames={half + 8} layout="none"><ShotScene s={a} dur={half + 8} /></Sequence>
      <Sequence from={half} durationInFrames={dur - half} layout="none"><ShotScene s={b} dur={dur - half} /></Sequence>
    </>
  );
};

/* ---------- outro ---------- */
const AGENTS = ["Claude Code", "Codex", "Gemini", "OpenCode", "Built-in"];
const Outro = () => {
  const f = useCurrentFrame();
  const { fps } = useVideoConfig();
  const logo = spring({ frame: f - 40, fps, config: { damping: 14 } });
  const head = prog(f, 44, 66);
  const out = interpolate(f, [BAR * 2 - 20, BAR * 2], [1, 0], clamp);
  return (
    <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", fontFamily: FONT, opacity: out }}>
      <div style={{ position: "absolute", top: 210, display: "flex", gap: 18, opacity: interpolate(f, [0, 8, 36, 50], [0, 1, 1, 0], clamp) }}>
        {AGENTS.map((a, i) => {
          const p = spring({ frame: f - i * 5, fps, config: { damping: 12 } });
          return <div key={a} style={{ padding: "18px 34px", borderRadius: 999, border: `1px solid ${LINE}`, background: PANEL, color: INK, fontSize: 34, fontWeight: 600, opacity: p, transform: `translateY(${(1 - p) * 40}px) scale(${0.8 + 0.2 * p})` }}>{a}</div>;
        })}
      </div>
      <div style={{ position: "absolute", top: 330, fontSize: 48, color: MUTED, opacity: interpolate(f, [8, 20, 36, 50], [0, 1, 1, 0], clamp) }}>Bring any ACP agent.</div>
      <div style={{ opacity: logo, transform: `scale(${0.6 + 0.4 * logo})` }}><Logo size={130} /></div>
      <div style={{ marginTop: 30, fontSize: 96, fontWeight: 700, color: INK, letterSpacing: -2.5, opacity: head, transform: `translateY(${(1 - head) * 30}px)` }}>Ship from spec to PR.</div>
      <div style={{ marginTop: 18, fontSize: 36, color: MUTED, fontFamily: MONO, opacity: head }}><span style={{ color: ACCENT }}>›</span> Super Agent</div>
    </AbsoluteFill>
  );
};

/* ---------- root composition ---------- */
/** `silent` skips <Audio/> for the CLI frame render (audio is mixed by render.sh); Studio plays it. */
export const Intro = ({ silent = false }: { silent?: boolean }) => (
  <AbsoluteFill>
    <Background />
    {!silent && <Html5Audio src={staticFile("audio/music.wav")} volume={0.9} />}
    {!silent && CUES.map((c, i) => <Sfx key={i} at={c.at} src={c.src} volume={c.volume} />)}
    <Sequence from={T.hook} durationInFrames={BAR * 3}><Hook /></Sequence>
    <Sequence from={T.pipeline} durationInFrames={BAR * 2 + 8}><SceneFade dur={BAR * 2 + 8}><Pipeline /></SceneFade></Sequence>
    <Sequence from={T.shot1} durationInFrames={SHOT_DUR + 8}><ShotScene s={SHOTS[0]} dur={SHOT_DUR + 8} /></Sequence>
    <Sequence from={T.shot2} durationInFrames={SHOT_DUR + 8}><ShotScene s={SHOTS[1]} dur={SHOT_DUR + 8} /></Sequence>
    <Sequence from={T.shot3} durationInFrames={SHOT_DUR + 8}><ShotScene s={SHOTS[2]} dur={SHOT_DUR + 8} /></Sequence>
    <Sequence from={T.shot4} durationInFrames={SHOT_DUR + 8}><ReviewKnowledge dur={SHOT_DUR + 8} /></Sequence>
    <Sequence from={T.outro} durationInFrames={BAR * 2}><Outro /></Sequence>
  </AbsoluteFill>
);
