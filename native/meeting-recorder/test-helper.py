#!/usr/bin/env python3
"""Exercise the packaged protocol and crash recovery without devices/network."""
import json
import pathlib
import selectors
import subprocess
import sys
import tempfile
import time
import wave


helper = pathlib.Path(sys.argv[1]).resolve()


def launch():
    return subprocess.Popen([str(helper), "--synthetic"], stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, bufsize=1)


def send(process, command, **values):
    process.stdin.write(json.dumps({"command": command, **values}) + "\n")
    process.stdin.flush()


def until(process, event, condition=lambda value: True):
    deadline = time.monotonic() + 8
    selector = selectors.DefaultSelector()
    selector.register(process.stdout, selectors.EVENT_READ)
    try:
        while time.monotonic() < deadline:
            if not selector.select(0.25):
                continue
            line = process.stdout.readline()
            if not line:
                raise AssertionError("Helper exited before " + event)
            value = json.loads(line)
            if value["event"] == "error" and event != "error":
                raise AssertionError(value["message"])
            if value["event"] == event and condition(value):
                return value
        raise AssertionError("Timed out waiting for " + event)
    finally:
        selector.close()


def check_wave(path, duration):
    with wave.open(str(path)) as audio:
        assert audio.getnchannels() == 1
        assert audio.getsampwidth() == 2
        assert audio.getframerate() == 16_000
        assert abs(audio.getnframes() / 16_000 - duration) < 0.01
        assert audio.readframes(audio.getnframes()) != b""
    assert path.stat().st_mode & 0o077 == 0


with tempfile.TemporaryDirectory(prefix="savit-recorder-protocol-") as temporary:
    root = pathlib.Path(temporary)
    result = subprocess.run([str(helper), "--self-test", "--directory", str(root / "self")],
                            capture_output=True, text=True, check=True)
    assert json.loads(result.stdout)["passed"]
    process = launch()
    directory = root / "capture"
    send(process, "start", directory=str(directory))
    assert until(process, "started")["microphone"] == "Synthetic microphone"
    until(process, "progress", lambda value: value["duration"] >= 0.5)
    send(process, "snapshot", path=str(directory / "part.wav"), from_seconds=0.1)
    snapshot = until(process, "snapshot")
    check_wave(directory / "part.wav", snapshot["duration"])
    send(process, "stop")
    stopped = until(process, "stopped")
    assert not stopped["interrupted"]
    check_wave(directory / "audio.wav", stopped["duration"])
    # The synthetic helper mutes output while exercising the real AVAudioPlayer
    # and its pre-volume meters; no microphone, network or user recording.
    send(process, "play", path=str(directory / "audio.wav"), position=0)
    playback = until(process, "playback", lambda value: value["playing"] and value.get("level", 0) > 0)
    assert 0 < playback["level"] <= 1
    send(process, "seek", position=0.2, seek_id=1)
    sought_playing = until(process, "playback", lambda value: value.get("seek_id") == 1)
    assert sought_playing["playing"] and abs(sought_playing["position"] - 0.2) < 0.1
    send(process, "seek", position=0.4, seek_id=2)
    latest = until(process, "playback", lambda value: value.get("seek_id") == 2)
    assert latest["playing"] and abs(latest["position"] - 0.4) < 0.1
    send(process, "pause")
    paused = until(process, "playback", lambda value: not value["playing"])
    assert paused["level"] == 0
    send(process, "seek", position=0.1, seek_id=3)
    sought = until(process, "playback", lambda value: not value["playing"] and abs(value["position"] - 0.1) < 0.02)
    assert sought["level"] == 0
    assert sought["seek_id"] == 3
    original_size = (directory / "audio.wav").stat().st_size
    send(process, "start", directory=str(directory))
    assert "preserved" in until(process, "error")["message"]
    assert (directory / "audio.wav").stat().st_size == original_size
    send(process, "shutdown")
    assert process.wait(timeout=5) == 0

    # Kill before the one-second checkpoint: the WAV header is stale, but the
    # source journal and physically written PCM survive the helper process.
    process = launch()
    directory = root / "crash"
    send(process, "start", directory=str(directory))
    until(process, "started")
    until(process, "progress", lambda value: value["duration"] >= 0.3)
    process.kill()
    process.wait(timeout=5)
    process = launch()
    send(process, "recover", directory=str(directory))
    recovered = until(process, "recovered")
    assert recovered["duration"] >= 0.3
    check_wave(directory / "audio.wav", recovered["duration"])
    send(process, "shutdown")
    assert process.wait(timeout=5) == 0

    process = launch()
    directory = root / "eof"
    send(process, "start", directory=str(directory))
    until(process, "started")
    until(process, "progress", lambda value: value["duration"] >= 0.3)
    process.stdin.close()
    stopped = until(process, "stopped")
    assert stopped["interrupted"]
    assert process.wait(timeout=5) == 0
    check_wave(directory / "audio.wav", stopped["duration"])

print("PASS: synthetic capture, mixed PCM WAV, metered playback/pause/seek, snapshot, duplicate protection, SIGKILL recovery, EOF finalization, transcript parser")
