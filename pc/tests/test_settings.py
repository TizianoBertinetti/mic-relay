import json

import pytest

import settings
from settings import Settings


@pytest.fixture
def config(tmp_path, monkeypatch):
    path = tmp_path / "MicRelay" / "config.json"
    monkeypatch.setattr(settings, "CONFIG_DIR", path.parent)
    monkeypatch.setattr(settings, "CONFIG_FILE", path)
    return path


def test_defaults_when_missing(config):
    s = Settings.load()
    assert s == Settings()
    assert (s.port, s.cam_port, s.speaker_port, s.control_port) == (5005, 5006, 5008, 5009)


def test_save_and_load_roundtrip(config):
    s = Settings(port=6000, theme="dark", voice_favorites=["deep"], voice_custom={"hp": 80})
    s.save()
    assert config.exists()
    assert Settings.load() == s


def test_unknown_keys_are_ignored(config):
    config.parent.mkdir(parents=True)
    config.write_text(json.dumps({"port": 7000, "removed_option": True}), encoding="utf-8")
    assert Settings.load().port == 7000


def test_corrupt_file_falls_back_to_defaults(config):
    config.parent.mkdir(parents=True)
    config.write_text("{no es json", encoding="utf-8")
    assert Settings.load() == Settings()


def test_mutable_defaults_are_not_shared():
    a, b = Settings(), Settings()
    a.voice_favorites.append("flat")
    assert b.voice_favorites == []


def test_startup_command_points_to_hub():
    cmd = settings._startup_command()
    assert "mic_hub.pyw" in cmd and cmd.endswith("--minimized")


def test_corrupt_file_is_kept_aside(config):
    config.parent.mkdir(parents=True, exist_ok=True)
    config.write_text("{no es json", encoding="utf-8")
    Settings.load()
    assert config.with_suffix(".json.corrupto").read_text(encoding="utf-8") == "{no es json"


def test_wrong_types_and_ports_fall_back(config):
    config.parent.mkdir(parents=True)
    config.write_text(json.dumps({"port": "5005", "cam_port": 80, "gain_pct": 150, "muted": "si"}), encoding="utf-8")
    s = Settings.load()
    assert (s.port, s.cam_port, s.gain_pct, s.muted) == (5005, 5006, 150, False)


def test_pair_key_is_not_saved_in_clear(config):
    import sys

    s = Settings(pair_key="q" * 43)
    s.save()
    raw = json.loads(config.read_text(encoding="utf-8"))
    if sys.platform == "win32":
        assert raw["pair_key"].startswith("dpapi:") and "q" * 43 not in raw["pair_key"]
    assert Settings.load().pair_key == "q" * 43
    assert not config.with_suffix(".json.tmp").exists()
