from mic_core import JitterBuffer

RATE = 48_000
MS = RATE * 2 // 1000  # bytes por milisegundo (PCM 16-bit mono)


def test_returns_silence_until_primed():
    buf = JitterBuffer(RATE, min_ms=40)
    buf.push(b"\x01\x00" * (10 * MS // 2))  # 10 ms, menos que el objetivo
    assert buf.pull(4) == bytes(4)


def test_plays_in_order_once_primed():
    buf = JitterBuffer(RATE, min_ms=20, adaptive=False)
    data = bytes(range(256)) * (40 * MS // 256)
    buf.push(data)
    assert buf.pull(100) == data[:100]
    assert buf.pull(100) == data[100:200]


def test_underrun_pads_with_silence_and_grows_target():
    buf = JitterBuffer(RATE, min_ms=20, adaptive=True)
    buf.push(b"\x7f\x00" * (20 * MS // 2))
    out = buf.pull(30 * MS)
    assert len(out) == 30 * MS
    assert out.endswith(bytes(10 * MS))
    assert buf.underruns == 1
    assert buf.target_ms > 20


def test_fixed_target_when_not_adaptive():
    buf = JitterBuffer(RATE, min_ms=20, adaptive=False)
    buf.push(bytes(20 * MS))
    buf.pull(30 * MS)
    assert buf.underruns == 1
    assert buf.target_ms == 20


def test_target_never_exceeds_max():
    buf = JitterBuffer(RATE, min_ms=20, max_ms=50, adaptive=True)
    for _ in range(20):
        buf.push(bytes(buf.target_ms * MS))
        buf.pull(10_000)
    assert buf.target_ms == 50


def test_drops_old_audio_when_backlog_grows():
    buf = JitterBuffer(RATE, min_ms=40, adaptive=False)
    buf.push(bytes(500 * MS))  # medio segundo atrasado
    assert len(buf._buf) == 40 * MS


def test_keeps_sample_alignment():
    buf = JitterBuffer(44_100, min_ms=7)
    assert buf._bytes(7) % 2 == 0
