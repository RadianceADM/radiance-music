#!/bin/bash
# The browser test's own songs, made here (nobody's music): tones with tags, covers and lyrics.
#   bash e2e/songs.sh OUTDIR
set -euo pipefail
out=$1
mkdir -p "$out"
cd "$out"
make() { # name freq colour artist album genre track seconds ext
    ffmpeg -loglevel error -y -f lavfi -i "color=c=$3:s=600x600" -frames:v 1 cover.png
    ffmpeg -loglevel error -y -f lavfi -i "sine=frequency=$2:duration=$8:sample_rate=44100" -f lavfi -i "anoisesrc=d=$8:c=pink:a=0.08:r=44100" -i cover.png \
        -filter_complex "[0][1]amix=inputs=2,aformat=channel_layouts=stereo[a]" -map "[a]" -map 2:v -c:v mjpeg -disposition:v attached_pic \
        -metadata title="$1" -metadata artist="$4" -metadata album="$5" -metadata genre="$6" -metadata track="$7" "$1.$9"
}
make "Amber Morning" 220 orange "Test Tones" "First Light" "Ambient" 1 40 mp3
make "Blue Hour" 330 blue "Test Tones" "First Light" "Ambient" 2 12 mp3
make "Cedar Road" 440 darkgreen "Sine Waves" "Field Notes" "Folk" 1 12 flac
make "Dawn Signal" 550 purple "Sine Waves" "Field Notes" "Folk" 2 12 m4a
printf '[00:01.00]First line of the test\n[00:05.00]Second line of the test\n[00:09.00]Third line of the test\n' > "Amber Morning.lrc"
printf 'not audio' > broken.mp3
rm cover.png
# a folder with folders in it, for Add a folder
mkdir -p "folder/in/deeper"
ffmpeg -loglevel error -y -f lavfi -i "sine=frequency=262:duration=8" -metadata title="Top Of The Folder" folder/top.mp3
ffmpeg -loglevel error -y -f lavfi -i "sine=frequency=294:duration=8" -metadata title="One Folder Down" folder/in/one.flac
ffmpeg -loglevel error -y -f lavfi -i "sine=frequency=349:duration=8" -metadata title="Two Folders Down" folder/in/deeper/two.mp3
# longer than the browser's decoder gets (30 minutes)
ffmpeg -loglevel error -y -f lavfi -i "anullsrc=r=44100:cl=stereo" -t 1860 -b:a 32k -metadata title="Thirty One Minutes" long.mp3
