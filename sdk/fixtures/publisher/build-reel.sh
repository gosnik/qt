#!/usr/bin/env bash
# Six seconds of original silent title cards for Instagram Author.
set -euo pipefail
mkdir -- "${1:?Pass a new output directory}"
cd "$1"
cat >reel.srt <<'SRT'
1
00:00:00,000 --> 00:00:03,000
Dawn on the water

2
00:00:03,000 --> 00:00:06,000
The light returns
SRT
ffmpeg -v error -nostdin -f lavfi -i 'color=c=0x182b39:s=540x960:r=30:d=6' \
  -vf "drawtext=font='DejaVu Sans':text='FIELD NOTES    /    COAST':x=43:y=98:fontsize=23:fontcolor=0xa3e6cd,
drawbox=x=43:y=154:w=454:h=2:c=0x98cfc1:t=fill,
drawtext=font='DejaVu Sans':text='●':x=202:y='630-t*58':fontsize=150:fontcolor=0xffbf75,
drawbox=x=0:y=570:w=540:h=390:c=0x195468:t=fill,
drawtext=font='DejaVu Sans':text='Dawn on the water':x=(w-tw)/2:y=705:fontsize=40:fontcolor=white:enable='lt(t,3)',
drawtext=font='DejaVu Sans':text='The light returns':x=(w-tw)/2:y=705:fontsize=40:fontcolor=white:enable='gte(t,3)'" \
  -c:v libx264 -threads 3 -preset fast -crf 19 -pix_fmt yuv420p -movflags +faststart reel.mp4
# Controls retain valid H.264, but cannot represent the reviewed portrait.
ffmpeg -v error -nostdin -display_rotation 90 -i reel.mp4 -c copy rotated.mp4
ffmpeg -v error -nostdin -i reel.mp4 -map 0:v -map 0:v -c copy two-tracks.mp4
ffmpeg -v error -nostdin -i reel.mp4 -vf 'scale=480:270' -t 1 -c:v libx264 -threads 2 landscape.mp4
if [[ ${2:-} == --speech ]]; then
  # Original narration matches the two SRT cues. Leave the silent input intact.
  ffmpeg -v error -nostdin -i reel.mp4 \
    -f lavfi -i "flite=text='Dawn on the water':voice=slt" \
    -f lavfi -i "flite=text='The light returns':voice=slt" \
    -filter_complex '[1:a]apad,atrim=duration=3[a];[2:a]apad,atrim=duration=3[b];[a][b]concat=n=2:v=0:a=1[voice]' \
    -map 0:v:0 -map '[voice]' -ar 48000 -ac 1 -c:v copy -c:a aac -movflags +faststart spoken.mp4
fi
