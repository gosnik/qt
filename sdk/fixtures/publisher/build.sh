#!/usr/bin/env bash
# Generate a silent, original motion-graphics fixture entirely offline.
set -euo pipefail
out=${1:?Pass a new output directory}
mkdir -- "$out"
cp "$(dirname "$0")/title-cards.srt" "$out/"
cd "$out"
filter="drawbox=x=90:y=82:w=1100:h=2:c=0x40515a:t=fill,
drawtext=font='DejaVu Sans':text='FIELD NOTES    /    DESIGN':x=90:y=107:fontsize=22:fontcolor=0xa3e6cd,
drawbox=x=90:y=595:w=1100:h=2:c=0x40515a:t=fill,
drawtext=font='DejaVu Sans':text='●':x='90+1080*t/36':y=582:fontsize=20:fontcolor=0xa3e6cd"
for i in 0 1 2; do
  from=$((i*12))
  title=$(sed -n "$((i*5+3))p" title-cards.srt)
  line=$(sed -n "$((i*5+4))p" title-cards.srt)
  active="gte(t,$from)*lt(t,$((from+12)))"
  filter+=",drawtext=font='DejaVu Sans':text='0$((i+1))   /   03':x=1080:y=107:fontsize=20:fontcolor=0xabc5cf:enable='$active',
drawtext=font='DejaVu Sans':text='$title':x=87:y='240+24*exp(-4*(t-$from))':fontsize=116:fontcolor=0xa3e6cd:enable='$active',
drawtext=font='DejaVu Sans':text='$line':x=90:y=414:fontsize=44:fontcolor=0xe9f3f8:enable='$active'"
done
ffmpeg -v error -nostdin -f lavfi -i 'color=c=0x16242c:s=1280x720:r=24:d=36' \
  -vf "$filter" -c:v libx264 -threads 4 -preset fast -crf 19 -pix_fmt yuv420p -movflags +faststart title-cards.mp4
ffmpeg -v error -nostdin -ss 25 -i title-cards.mp4 -frames:v 1 thumbnail.png
ffprobe -v error -show_entries format=duration -of csv=p=0 title-cards.mp4
