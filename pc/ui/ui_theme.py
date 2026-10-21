"""Sistema de diseño de Mic Relay.

El tema y los componentes viven en el paquete `uplifto-ui` (una sola copia para Streamer Hub,
Mic Relay y Postulaciones: https://github.com/TizianoBertinetti/uplifto-ui). Acá va solo lo propio
de Mic Relay: inicial del sello y los estilos de sus pantallas.
Un estilo que sirve para cualquier app se agrega en uplifto-ui, no acá.
"""

from uplifto_ui import configure
from uplifto_ui.kit import NavItem
from uplifto_ui.theme import (  # noqa: F401  (lo usan las pantallas)
    BASE_FONT_PX,
    FONT_STACKS,
    PALETTES,
    STATES,
    Theme,
    app_icon,
    build_palette,
    build_stylesheet,
    icon_path,
    paint_seal,
    theme,
)

# La vista previa de la cámara escribe sus avisos con el color de las vistas previas
_EXTRA_QSS = r"""
#previewFrame { color: ${preview_ink}; }
"""

configure("micrelay_ui", seal_char="M", seal_font="ui", extra_qss=_EXTRA_QSS)
# Pocas secciones: el índice lateral usa entradas más altas
NavItem.HEIGHT = 38
