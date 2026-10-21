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
