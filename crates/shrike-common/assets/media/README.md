# Shrike logo

`logo.png` (140x140 RGBA) is the Shrike logo. Core embeds it
(`shrike_common::assets::media::LOGO`) and shows it as its own icon: the
toast badge (`Shrike Core: Init OK`, warnings, errors raised by Core) and the
default tile icon for apps that bring none (`shrike_core::media::logo`,
decoded once and scaled to 64x64). Swap the file to change all of them.

# Test card video

`testcard.mp4` is a generated TV test card: 120 s, 640x480, 30 fps H.264
(yuv420p) with a 1 kHz AAC audio track, 1.4 MB. It is the generic media asset
the tests in `crates/shrike-core/src/media/` decode: the video track through
Media Foundation (`video.rs`: full colour frames, a new frame every tick) and
the audio track through rodio (`audio.rs`). `phone-test` plays the same file
on the phone display.

It is produced from FFmpeg's built-in `lavfi` sources only (SMPTE colour bars,
a moving white sweep, a grid, text drawn with the embedded HarmonyOS Sans
subset and a sine tone), so it contains no third-party footage or music and is
redistributed with this repository like the rest of the source.

Regenerate (FFmpeg 7 or newer, `--enable-libx264`):

    ffmpeg -y \
      -f lavfi -i "smptebars=size=640x480:rate=30:duration=120" \
      -f lavfi -i "color=c=white:s=8x480:r=30:d=120" \
      -f lavfi -i "sine=frequency=1000:sample_rate=48000:duration=120" \
      -/filter_complex graph.txt \
      -map "[v]" -map "2:a" \
      -c:v libx264 -preset slow -crf 28 -pix_fmt yuv420p -g 60 \
      -c:a aac -b:a 32k -shortest -movflags +faststart \
      -metadata title="Shrike test card" testcard.mp4

with `graph.txt` (replace `fontfile` with the path of
`crates/shrike-common/assets/fonts/HarmonyOS_Sans.ttf`, a colon in the path
escaped as `\:`):

    [0:v]drawgrid=w=80:h=80:t=1:c=white@0.22,
    drawtext=fontfile='<path>/HarmonyOS_Sans.ttf':text='SHRIKE TEST CARD':fontsize=38:fontcolor=white:borderw=3:bordercolor=black:x=(w-text_w)/2:y=h-96,
    drawtext=fontfile='<path>/HarmonyOS_Sans.ttf':text='640x480  30 FPS  1 KHZ':fontsize=22:fontcolor=white:borderw=2:bordercolor=black:x=(w-text_w)/2:y=h-46[bg];
    [bg][1:v]overlay=x='mod(t*160\,W-w)':y=0[v]
