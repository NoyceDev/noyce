#!/usr/bin/env bash
# Turn a recorded master (lossless .mkv from web/playwright.readme.config.ts) into README media:
#   readme-media.sh <name> <in.mkv> [trim_start_s] [duration_s] [width] [poster_second]
# Writes docs/readme/media/<name>.webp (animated) and <name>.poster.jpg, then prints sizes.
# Budget: each clip under 800 KB (hard cap 1.2 MB), 15 fps, 960 px wide. Quality steps down until it fits.
set -euo pipefail
name=$1; in=$2; ss=${3:-0}; dur=${4:-10}; width=${5:-960}; poster=${6:-$(( ${4:-10} - 1 ))}
out="$(cd "$(dirname "$0")/.." && pwd)/docs/readme/media"
mkdir -p "$out"
# ffmpeg's WebP encoder writes every frame in full, which is several times larger than the
# frame-difference encoding that Pillow's WebPAnimEncoder produces, so frames go through Pillow
# (python3 -m venv v && v/bin/pip install pillow; set READMEPY=v/bin/python).
PY=${READMEPY:-python3}
frames=$(mktemp -d)
trap 'rm -rf "$frames"' EXIT
for step in "90 $width" "70 $width" "60 $width" "50 $width" "45 880" "40 800"; do
  set -- $step; q=$1; w=$2; [ "$w" -gt "$width" ] && w=$width
  rm -f "$frames"/*.png
  ffmpeg -v error -y -ss "$ss" -t "$dur" -i "$in" -vf "fps=15,scale=${w}:-2:flags=lanczos" "$frames/%04d.png"
  "$PY" - "$frames" "$out/$name.webp" "$q" <<'PYEOF'
import glob, sys
from PIL import Image
files = sorted(glob.glob(sys.argv[1] + '/*.png'))
imgs = [Image.open(f).convert('RGB') for f in files]
# The last frame is held for a second so the loop rests on the finished state.
durations = [66] * (len(imgs) - 1) + [1000]
imgs[0].save(sys.argv[2], save_all=True, append_images=imgs[1:], duration=durations, loop=0, quality=int(sys.argv[3]), method=4, kmin=3, kmax=30)
PYEOF
  size=$(stat -c %s "$out/$name.webp")
  [ "$size" -le 800000 ] && break
done
fps=15
ffmpeg -v error -y -ss "$(awk "BEGIN{print $ss+$poster}")" -i "$in" -frames:v 1 -vf "scale=${width}:-1" -q:v 4 "$out/$name.poster.jpg"
echo "$name: webp $(( size / 1024 )) KB (${fps}fps ${w}px q$q), poster $(( $(stat -c %s "$out/$name.poster.jpg") / 1024 )) KB"
