#!/usr/bin/env python3
"""Regenerate Shrike's dispatch voice lines.

    pip install edge-tts imageio-ffmpeg
    python tools/make_voice.py

edge-tts speaks each line below (free, no key or GPU needed); ffmpeg then
makes it sound like a phone/radio channel (320-3200 Hz band, compressed, a
Quindar beep in front) and writes packages/shrike/assets/<name>.opus. ffmpeg is
taken from PATH, or from imageio-ffmpeg when it is installed.
"""

from __future__ import annotations

import asyncio
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

try:
    import edge_tts
except ImportError:
    sys.exit("edge-tts not found: pip install edge-tts imageio-ffmpeg")

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "packages" / "shrike" / "assets"

# A calm, professional American dispatcher. Swap for en-US-JennyNeural or
# en-US-AriaNeural for another female voice, or en-US-AndrewNeural /
# en-US-GuyNeural for a male one.
VOICE = "en-US-AvaMultilingualNeural"
RATE = "+10%"  # a touch faster: a dispatcher keeping the channel moving
PITCH = "-2Hz"  # a touch flatter: calm and clipped

# The words of each line, in the order they are rendered.
LINES = [
    ("answer", "Emergency services, what is the location of your emergency?"),
    ("police", "Copy that. All available units in the vicinity, respond Code 3 to caller's GPS coordinates."),
    ("fire", "10-4, dispatching nearest Engine Company to your location. Stand clear of the structure."),
    ("ems", "Rescue unit is en route, ETA two minutes. Stay on the line if the patient is unresponsive."),
    ("tow", "10-4, dispatching a tow truck to your location. Stay with your vehicle."),
    ("busy", "I'm sorry, all units are currently busy. Please try again shortly."),
    ("bye", "Copy that. Dispatch out."),
]

# Speech -> narrow band (old phone line / radio) -> compressed and made louder,
# with a 1000 Hz Quindar beep (80 ms) in front. ffmpeg's sine source runs at
# 1/8 amplitude, hence the 2.0 on the beep.
FMT = "aresample=48000,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=mono"
RADIO = (
    f"[0:a]{FMT},highpass=f=320,lowpass=f=3200,"
    "acompressor=threshold=-24dB:ratio=4:attack=5:release=50,volume=4.0,"
    "adelay=80:all=1[voice];"
    f"sine=frequency=1000:sample_rate=48000:duration=0.08,{FMT},volume=2.0,"
    "afade=t=in:st=0:d=0.004,afade=t=out:st=0.065:d=0.015[beep];"
    "[beep][voice]concat=n=2:v=0:a=1,alimiter=limit=0.9:level=false[out]"
)


def ffmpeg_exe() -> str:
    found = shutil.which("ffmpeg")
    if found:
        return found
    try:
        import imageio_ffmpeg
    except ImportError:
        sys.exit("ffmpeg not found: put it on PATH, or pip install imageio-ffmpeg")
    return imageio_ffmpeg.get_ffmpeg_exe()


async def speak(text: str, out: Path) -> None:
    last: Exception | None = None
    for _ in range(3):
        try:
            await edge_tts.Communicate(text, VOICE, rate=RATE, pitch=PITCH).save(str(out))
            if out.stat().st_size > 0:
                return
        except Exception as e:  # network hiccup: ask Microsoft again
            last = e
            await asyncio.sleep(1.5)
    raise RuntimeError(f"edge-tts failed for {out.stem}: {last}")


def render(ff: str, raw: Path, out: Path) -> None:
    subprocess.run(
        [ff, "-y", "-hide_banner", "-loglevel", "error", "-i", str(raw),
         "-filter_complex", RADIO, "-map", "[out]",
         "-c:a", "libopus", "-b:a", "32k", "-ac", "1", "-ar", "48000", str(out)],
        check=True,
    )


async def main() -> None:
    ff = ffmpeg_exe()
    ASSETS.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="shrike-voice-") as tmp:
        work = Path(tmp)
        for name, text in LINES:
            raw = work / f"{name}.mp3"
            out = work / f"{name}.opus"
            await speak(text, raw)
            render(ff, raw, out)
            target = ASSETS / f"{name}.opus"
            target.write_bytes(out.read_bytes())
            print(f"{target.name:<12} {out.stat().st_size:>6} bytes  {text}")


if __name__ == "__main__":
    asyncio.run(main())
