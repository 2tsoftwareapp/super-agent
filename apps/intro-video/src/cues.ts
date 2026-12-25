// Sound-effect cue sheet in absolute frames. Used by the composition (<Sfx/>) and by render.sh,
// which mixes the same cues with ffmpeg (Remotion's own audio mux is unavailable, see render.sh).
export type Cue = { at: number; src: string; volume: number };

const BAR = 72;
const cues: Cue[] = [];
const add = (at: number, src: string, volume: number) => cues.push({ at: Math.round(at), src, volume });

// hook
add(0, "whoosh", 0.4);
add(72, "whoosh", 0.4);
add(144, "impact", 0.7);
const tagline = "spec-native AI for your codebase";
for (let i = 0; i < tagline.length; i++) add(176 + i * 1.4, "tick", 0.22);

// pipeline: typing, send, four steps lighting up
const P = BAR * 3;
add(P, "whoosh", 0.35);
const cmd = "/speckit.specify Live PR review for teams";
for (let i = 0; i < cmd.length; i++) add(P + 12 + i * 1.3, "tick", 0.2);
add(P + 62, "pop", 0.5);
add(P + 84, "ding", 0.45);
add(P + 99, "ding2", 0.45);
add(P + 114, "ding3", 0.45);
add(P + 129, "success", 0.5);

// screenshot scenes
add(BAR * 5, "whoosh", 0.35);
add(BAR * 7, "whoosh", 0.35);
add(BAR * 7 + 92, "pop", 0.6);
add(BAR * 9, "whoosh", 0.35);
add(BAR * 11, "whoosh", 0.35);
add(BAR * 11 + 52, "pop", 0.6);
add(BAR * 12, "whoosh", 0.3);

// outro
const O = BAR * 13;
add(O, "whoosh", 0.35);
for (let i = 0; i < 5; i++) add(O + i * 5, "pop", 0.3);
add(O + 40, "whoosh-down", 0.3);
add(O + 44, "impact", 0.6);

export const CUES = cues;
