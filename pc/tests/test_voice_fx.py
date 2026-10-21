import numpy as np
import pytest

from voice_fx import BAND_FREQS, BUILTIN, CUSTOM_ID, Voice, VoiceChain, custom_default, filter_chain, response_db

RATE = 48_000


def by_id(voice_id: str) -> Voice:
    return next(v for v in BUILTIN if v.id == voice_id)


def tone(freq: float, seconds: float = 0.5, amp: float = 0.3) -> bytes:
    t = np.arange(int(RATE * seconds)) / RATE
    return (amp * 32767 * np.sin(2 * np.pi * freq * t)).astype("<i2").tobytes()


def rms(pcm: bytes) -> float:
    s = np.frombuffer(pcm, dtype="<i2").astype(float)
    return float(np.sqrt(np.mean(s ** 2)))


def test_builtin_ids_are_unique_and_flat_first():
    ids = [v.id for v in BUILTIN]
    assert len(ids) == len(set(ids))
    assert ids[0] == "flat" and BUILTIN[0].is_flat
    assert CUSTOM_ID not in ids
    assert custom_default().is_flat


def test_every_builtin_has_five_bands():
    assert all(len(v.gains) == len(BAND_FREQS) for v in BUILTIN)


def test_from_dict_ignores_unknown_and_pads_gains():
    v = Voice.from_dict({"id": "x", "name": "X", "gains": [3, 2], "hp": 80, "extra": 1})
    assert v.gains == [3, 2, 0.0, 0.0, 0.0]
    assert v.hp == 80


def test_dict_roundtrip():
    v = by_id("broadcast_low")
    assert Voice.from_dict(v.to_dict()) == v


def test_copy_does_not_share_gains():
    v = by_id("deep")
    c = v.copy(name="Mía", group="user")
    c.gains[0] = -9
    assert v.gains[0] == 6 and c.name == "Mía"


def test_filter_chain_flat_only_limits_and_formats():
    names = [name for name, _ in filter_chain(by_id("flat"), RATE)]
    assert names == ["alimiter", "aformat"]


def test_filter_chain_walkie_talkie():
    chain = dict(filter_chain(by_id("walkie"), RATE))
    assert chain["highpass"] == "f=350"
    assert chain["lowpass"] == "f=3200"
    assert "acompressor" in chain
    assert chain["aformat"].endswith(f"sample_rates={RATE}")


def test_response_is_flat_for_flat_voice():
    freqs = np.geomspace(20, 20_000, 64)
    assert np.allclose(response_db(by_id("flat"), freqs), 0)


def test_response_peaks_where_band_is_boosted():
    v = Voice("t", "T", gains=[0, 0, 9, 0, 0])
    freqs = np.array([100.0, 1000.0, 10_000.0])
    resp = response_db(v, freqs)
    assert resp[1] == pytest.approx(9, abs=0.3)
    assert abs(resp[0]) < 1 and abs(resp[2]) < 1


def test_response_highpass_cuts_lows():
    resp = response_db(Voice("t", "T", hp=300), np.array([50.0, 5000.0]))
    assert resp[0] < -20 and abs(resp[1]) < 0.1


def test_flat_chain_is_passthrough():
    pcm = tone(440)
    assert VoiceChain().process(pcm, RATE) is pcm


def test_disabled_chain_is_passthrough():
    chain = VoiceChain()
    chain.set_voice(by_id("walkie"))
    chain.enabled = False
    pcm = tone(440)
    assert chain.process(pcm, RATE) is pcm


def test_highpass_attenuates_low_tone():
    chain = VoiceChain()
    chain.set_voice(Voice("hp", "HP", hp=1000))
    low = b"".join(chain.process(tone(60, 0.1), RATE) for _ in range(5))
    chain.set_voice(Voice("hp", "HP", hp=1000))
    high = b"".join(chain.process(tone(5000, 0.1), RATE) for _ in range(5))
    assert len(low) % 2 == 0 and low
    assert rms(low) < rms(high) / 10


def test_gain_boosts_signal():
    chain = VoiceChain()
    chain.set_voice(Voice("g", "G", gain_db=6))
    out = b"".join(chain.process(tone(440, 0.1, amp=0.1), RATE) for _ in range(5))
    assert rms(out) == pytest.approx(rms(tone(440, 0.1, amp=0.1)) * 2, rel=0.15)
