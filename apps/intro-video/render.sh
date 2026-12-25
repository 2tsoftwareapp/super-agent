#!/usr/bin/env bash
# Renders out/intro.mp4 (video + soundtrack).
# Remotion's own ffmpeg/audio step is broken by the repo-wide `cross-spawn` pnpm override (execa@5 needs
# cross-spawn 7.0.x), so: render a JPEG sequence, then encode and mix audio with system ffmpeg.
# Audio = public/audio/music.wav + the SFX cue sheet in src/cues.ts (same cues the Studio preview plays).
set -euo pipefail
cd "$(dirname "$0")"
[ -f public/audio/tick.wav ] || python3 scripts/make-audio.py
rm -rf out/frames && mkdir -p out
npx remotion render src/index.ts Intro out/frames --sequence --image-format=jpeg --jpeg-quality=95 --props='{"silent":true}'

# cue sheet -> ffmpeg inputs + adelay/amix filter graph
node --input-type=module -e '
import { CUES } from "./src/cues.ts";
const FPS = 30;
let inputs = ["-i", "public/audio/music.wav"], f = ["[1:a]volume=0.9[m]"], labels = ["[m]"];
CUES.forEach((c, i) => {
  inputs.push("-i", `public/audio/${c.src}.wav`);
  const ms = Math.round((c.at / FPS) * 1000);
  f.push(`[${i + 2}:a]adelay=${ms}|${ms},volume=${c.volume}[s${i}]`);
  labels.push(`[s${i}]`);
});
f.push(`${labels.join("")}amix=inputs=${labels.length}:normalize=0,alimiter=limit=0.95[a]`);
console.log(JSON.stringify({ inputs, graph: f.join(";") }));
' > out/mix.json
python3 - <<'PY'
import json, subprocess
m = json.load(open("out/mix.json"))
try:
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-framerate", "30", "-pattern_type", "glob", "-i", "out/frames/element-*.jpeg",
                *m["inputs"], "-filter_complex", m["graph"], "-map", "0:v", "-map", "[a]",
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18", "-c:a", "aac", "-b:a", "192k",
                "-shortest", "-movflags", "+faststart", "out/intro.mp4"], check=True)
except subprocess.CalledProcessError:
    raise SystemExit("ffmpeg mix failed")
PY
rm -rf out/frames out/mix.json
echo "out/intro.mp4 ready"
