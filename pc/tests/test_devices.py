from mic_core import OutputDevice, find_cable, resolve_device

SPEAKERS = OutputDevice(0, "Speakers (Realtek)", "Windows WASAPI")
CABLE_WASAPI = OutputDevice(1, "CABLE Input (VB-Audio Virtual Cable)", "Windows WASAPI")
CABLE_MME = OutputDevice(2, "CABLE Input (VB-Audio Virtual C", "MME")
DEVICES = [SPEAKERS, CABLE_WASAPI, CABLE_MME]


def test_key_and_label():
    assert CABLE_WASAPI.key == "CABLE Input (VB-Audio Virtual Cable)|Windows WASAPI"
    assert CABLE_WASAPI.label.endswith("[WASAPI]")


def test_is_cable():
    assert CABLE_MME.is_cable
    assert not SPEAKERS.is_cable


def test_find_cable_prefers_mme():
    assert find_cable(DEVICES) == CABLE_MME


def test_find_cable_none():
    assert find_cable([SPEAKERS]) is None


def test_resolve_by_exact_key():
    assert resolve_device(SPEAKERS.key, DEVICES) == SPEAKERS


def test_resolve_by_name_when_api_changed():
    assert resolve_device("Speakers (Realtek)|MME", DEVICES) == SPEAKERS


def test_resolve_missing_device():
    assert resolve_device("Auriculares|MME", DEVICES) is None


def test_resolve_empty_key_means_cable():
    assert resolve_device("", DEVICES) == CABLE_MME
