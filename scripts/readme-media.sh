#!/usr/bin/env bash
# Turn a recorded WebM (see web/playwright.readme.config.ts) into README media:
#   readme-media.sh <name> <in.webm> [trim_start_s] [duration_s] [width] [poster_second]
# Writes docs/readme/media/<name>.webp (animated) and <name>.poster.jpg, then prints sizes.
# Budget: each clip under 800 KB (hard cap 1.2 MB). Quality steps down until it fits.
set -euo pipefail
name=$1; in=$2; ss=${3:-0}; dur=${4:-10}; width=${5:-960}; poster=${6:-$(( ${4:-10} - 1 ))}
out="$(cd "$(dirname "$0")/.." && pwd)/docs/readme/media"
mkdir -p "$out"
# fps, width ceiling, quality: the recording's compression noise defeats frame deltas, so denoise first
# and step down until the file fits the budget.
for step in "12 $width 50" "10 $width 45" "10 880 42" "8 800 42" "8 720 38"; do
  set -- $step; fps=$1; w=$2; q=$3; [ "$w" -gt "$width" ] && w=$width
  ffmpeg -v error -y -ss "$ss" -t "$dur" -i "$in" \
    -vf "fps=$fps,scale=${w}:-1:flags=lanczos,hqdn3d=3:3:8:8" -c:v libwebp -lossless 0 -quality "$q" -compression_level 6 -loop 0 -an "$out/$name.webp"
  size=$(stat -c %s "$out/$name.webp")
  [ "$size" -le 800000 ] && break
done
ffmpeg -v error -y -ss "$(awk "BEGIN{print $ss+$poster}")" -i "$in" -frames:v 1 -vf "scale=${width}:-1" -q:v 4 "$out/$name.poster.jpg"
echo "$name: webp $(( size / 1024 )) KB (${fps}fps ${w}px q$q), poster $(( $(stat -c %s "$out/$name.poster.jpg") / 1024 )) KB"
