#!/bin/sh
# Records the launch demo from the real app (headless, via egui_kittest) and
# assembles site/demo.mp4, site/demo.gif and site/demo-poster.png.
# Needs a GPU, rsvg-convert and ffmpeg. Uses synthetic text and a temporary profile.
set -eu

repo_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
demo="$repo_dir/scripts/demo"
out="$repo_dir/site"
work=$(mktemp -d "${TMPDIR:-/tmp}/promptpad-demo.XXXXXX")
trap 'rm -r "$work"' EXIT
for tool in rsvg-convert ffmpeg cargo; do
    command -v "$tool" >/dev/null || { echo "$tool is required." >&2; exit 1; }
done

mkdir -p "$work/frames" "$out"
(cd "$repo_dir" && PROMPTPAD_DEMO_DIR="$work/frames" cargo test --locked record_demo -- --ignored --quiet)
frames=$(ls "$work/frames" | wc -l | tr -d ' ')
test "$frames" -gt 0 || { echo "No frames were recorded." >&2; exit 1; }

for svg in backdrop mask lights card-title card-ctrlg card-end; do
    rsvg-convert "$demo/$svg.svg" -o "$work/$svg.png"
done

enc="-c:v libx264 -pix_fmt yuv420p -r 30 -preset slow -crf 20"
# The app frames, with window controls and rounded corners, on the backdrop.
ffmpeg -loglevel error -y -framerate 30 -i "$work/frames/app-%05d.png" -i "$work/backdrop.png" \
    -i "$work/mask.png" -i "$work/lights.png" \
    -filter_complex "[0][3]overlay=0:0[a];[2]format=gray[m];[a][m]alphamerge[w];[1][w]overlay=160:100" \
    $enc "$work/app.mp4"
card() { ffmpeg -loglevel error -y -loop 1 -t "$2" -i "$work/$1.png" $enc "$work/$1.mp4"; }
card card-title 2.5
card card-ctrlg 3
card card-end 4

# Cross-fade the four parts (0.5 s each).
app=$(awk "BEGIN { print $frames / 30 }")
o1=2.0
o2=$(awk "BEGIN { print $o1 + 3 - 0.5 }")
o3=$(awk "BEGIN { print $o2 + $app - 0.5 }")
ffmpeg -loglevel error -y -i "$work/card-title.mp4" -i "$work/card-ctrlg.mp4" -i "$work/app.mp4" -i "$work/card-end.mp4" \
    -filter_complex "[0][1]xfade=transition=fade:duration=0.5:offset=$o1[a];[a][2]xfade=transition=fade:duration=0.5:offset=$o2[b];[b][3]xfade=transition=fade:duration=0.5:offset=$o3,scale=1600:-2:flags=lanczos[v]" \
    -map "[v]" $enc -movflags +faststart "$out/demo.mp4"

ffmpeg -loglevel error -y -i "$out/demo.mp4" \
    -vf "fps=12,scale=960:-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=128[p];[s1][p]paletteuse=dither=bayer:bayer_scale=4" \
    "$out/demo.gif"
ffmpeg -loglevel error -y -ss "$(awk "BEGIN { print $o2 + 0.6 + ($frames - 120) / 30 }")" -i "$out/demo.mp4" -frames:v 1 "$out/demo-poster.png"
ls -l "$out/demo.mp4" "$out/demo.gif" "$out/demo-poster.png"
