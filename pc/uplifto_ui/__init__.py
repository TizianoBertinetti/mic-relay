"""Kit de interfaz de las apps de Uplifto (Streamer Hub, Mic Relay, Postulaciones).

    from uplifto_ui import configure
    from uplifto_ui import kit as ui
    from uplifto_ui.theme import theme

    configure("mi_app", seal_char="M")
    theme.apply("light")
"""

from .theme import configure

__all__ = ["configure"]
__version__ = "0.1.0"
