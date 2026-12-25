//! Visita guiada: oscurece la ventana, deja un hueco sobre el control que toca usar y avanza sola cuando la persona lo
//! usa. Empieza preguntando si la app ya está en el celular y, si no, la instala o dice de dónde bajarla.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use creamui::core::layout::{Dimension, LengthPercentageAuto, Position, Rect as Edges, Size as LSize, Style};
use creamui::core::{BoxedWidget, Painter, Rect, Size, Styled, Widget};
use creamui::theme::Color;
use creamui::widgets::layout::{Align, Flex, Wrap};
use creamui::widgets::raw::{RawText, RawView};
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant};

use crate::mic;
use crate::phone_app::{self, AdbDevice, AdbScan, PairCode};
use crate::ui::device::Device;
use crate::ui::page_home::Row;
use crate::ui::phone_update::{self, Progress};
use crate::ui::theme::UpliftoTokens;
use crate::ui::{phone, widgets, Stage, UiState, OBS_URL, VBCABLE_URL};
use crate::update_check::RELEASES_URL;
use crate::video;

const CARD_W: f32 = 372.0;
const GAP: f32 = 14.0;
/// Alto de la barra de arriba y de la de estado: ahí no llega lo que se desplaza.
const BODY_TOP: f32 = 55.0;
const BODY_BOTTOM: f32 = 29.0;
const SCAN_EVERY: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// ¿Ya está la app en el celular?
    Ask,
    Usb,
    Wireless,
    Link,
    OpenPhone,
    ShowQr,
    ScanQr,
    Camera,
    Mic,
    Programs,
}

/// Lo que la visita puede señalar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    PhoneRow,
    QrButton,
    Qr,
    CameraPower,
    MicPower,
    /// La tarjeta de la propia visita, para saber cuánto mide.
    Card,
}

impl Step {
    fn target(self) -> Option<Target> {
        match self {
            Step::OpenPhone => Some(Target::PhoneRow),
            Step::ShowQr => Some(Target::QrButton),
            Step::ScanQr => Some(Target::Qr),
            Step::Camera => Some(Target::CameraPower),
            Step::Mic => Some(Target::MicPower),
            _ => None,
        }
    }

    /// Número de paso: elegir cómo instalar no suma pasos, y emparejar es uno solo.
    fn number(self) -> usize {
        match self {
            Step::Ask | Step::Usb | Step::Wireless | Step::Link => 1,
            Step::OpenPhone | Step::ShowQr | Step::ScanQr => 2,
            Step::Camera => 3,
            Step::Mic => 4,
            Step::Programs => 5,
        }
    }

    fn after(self) -> Option<Step> {
        match self {
            Step::Ask | Step::Usb | Step::Wireless | Step::Link => Some(Step::OpenPhone),
            Step::OpenPhone | Step::ShowQr | Step::ScanQr => Some(Step::Camera),
            Step::Camera => Some(Step::Mic),
            Step::Mic => Some(Step::Programs),
            Step::Programs => None,
        }
    }
}

const STEPS: usize = 5;

/// Lo que la visita mira de la app para saber si el paso ya está hecho.
#[derive(Debug, Clone, Copy, Default)]
struct Seen {
    phone_open: bool,
    qr_visible: bool,
    paired_now: bool,
    camera_on: bool,
    mic_on: bool,
}

/// A qué paso pasar según lo que ya hizo la persona; `None` si sigue en el mismo.
fn advance(step: Step, seen: Seen) -> Option<Step> {
    let next = match step {
        Step::Ask | Step::OpenPhone | Step::ShowQr | Step::ScanQr if seen.paired_now => Step::Camera,
        Step::OpenPhone if seen.phone_open => Step::ShowQr,
        Step::ShowQr if !seen.phone_open => Step::OpenPhone,
        Step::ShowQr if seen.qr_visible => Step::ScanQr,
        // El QR se oculta solo al minuto
        Step::ScanQr if !seen.qr_visible => Step::ShowQr,
        Step::Camera if seen.camera_on => Step::Mic,
        Step::Mic if seen.mic_on => Step::Programs,
        _ => return None,
    };
    Some(next)
}

/// Estado de la visita que no redibuja por sí solo.
#[derive(Default)]
pub struct TourState {
    rects: HashMap<Target, Rect>,
    scan: Option<AdbScan>,
    scanning: bool,
    next_scan: Option<Instant>,
    pair: Option<PairCode>,
    getting_adb: bool,
    adb_error: String,
    installed: bool,
    /// Última posición desde la que se desplazó la página, para no insistir si no se puede más.
    scrolled_from: Option<f32>,
    scroll: f32,
}

pub fn start(st: &UiState) {
    *st.tour_state.borrow_mut() = TourState::default();
    forget_result(st);
    st.show_stage(Stage::Camera);
    st.tour.set(Some(Step::Ask));
}

/// Olvida cómo terminó la instalación anterior, pero no una que sigue en curso.
fn forget_result(st: &UiState) {
    let mut progress = st.phone_update.borrow_mut();
    if matches!(*progress, Progress::Done(_) | Progress::Failed(_)) {
        *progress = Progress::Idle;
    }
}

fn go(st: &UiState, step: Option<Step>) {
    {
        let mut ts = st.tour_state.borrow_mut();
        ts.scan = None;
        ts.next_scan = None;
        ts.scrolled_from = None;
        ts.pair = (step == Some(Step::Wireless)).then(PairCode::new);
    }
    if matches!(step, Some(Step::Usb | Step::Wireless)) {
        forget_result(st);
    }
    st.tour.set(step);
    st.bump();
}

/// Lo llama el reloj de la interfaz.
pub fn tick(st: &Rc<UiState>) {
    let Some(step) = st.tour.peek() else { return };
    if matches!(step, Step::Usb | Step::Wireless) {
        if matches!(*st.phone_update.borrow(), Progress::Done(_)) {
            st.tour_state.borrow_mut().installed = true;
            go(st, Some(Step::OpenPhone));
        } else {
            scan(st, step);
        }
        return;
    }
    let seen = Seen {
        phone_open: st.open_row.peek() == Some(Row::Phone),
        qr_visible: st.qr_visible.peek(),
        paired_now: phone::is_connected(st) || st.any_peer(),
        camera_on: Device::Camera.engine_state(st) == "connected",
        mic_on: Device::Mic.engine_state(st) == "connected",
    };
    if let Some(next) = advance(step, seen) {
        go(st, Some(next));
        return;
    }
    bring_into_view(st, step);
    // El desplazamiento no redibuja por sí solo, y el hueco tiene que seguir al control
    let scroll = st.page_scroll.peek();
    if st.tour_state.borrow().scroll != scroll {
        st.tour_state.borrow_mut().scroll = scroll;
        st.bump();
    }
}

/// Si lo que hay que tocar quedó fuera de la vista, desplaza la página.
fn bring_into_view(st: &UiState, step: Step) {
    let Some(target) = step.target() else { return };
    let delta = {
        let mut ts = st.tour_state.borrow_mut();
        let Some(rect) = ts.rects.get(&target).copied() else { return };
        let delta = scroll_delta(rect, st.tour_view_h.get());
        if delta.abs() < 1.0 || ts.scrolled_from == Some(rect.y) {
            return;
        }
        ts.scrolled_from = Some(rect.y);
        delta
    };
    st.page_scroll.set((st.page_scroll.peek() + delta).max(0.0));
}

/// Cuánto hay que bajar (o subir, si es negativo) para ver `rect` entero; si no entra, desde su comienzo.
fn scroll_delta(rect: Rect, view_h: f32) -> f32 {
    let (top, bottom) = (BODY_TOP + 14.0, view_h - BODY_BOTTOM - 14.0);
    if rect.y < top {
        rect.y - top
    } else {
        (rect.y + rect.height - bottom).clamp(0.0, rect.y - top)
    }
}

fn scan(st: &Rc<UiState>, step: Step) {
    let busy = matches!(*st.phone_update.borrow(), Progress::Busy(_));
    let Some(app) = st.app.borrow().clone() else { return };
    let pair = {
        let mut ts = st.tour_state.borrow_mut();
        if busy || ts.scanning || ts.getting_adb || ts.next_scan.is_some_and(|at| Instant::now() < at) {
            return;
        }
        ts.scanning = true;
        ts.pair.clone()
    };
    let st_c = st.clone();
    app.spawn_background(
        move || phone_app::scan(pair.as_ref()),
        move |found| {
            let changed = {
                let mut ts = st_c.tour_state.borrow_mut();
                ts.scanning = false;
                ts.next_scan = Some(Instant::now() + SCAN_EVERY);
                let same_step = st_c.tour.peek() == Some(step);
                let changed = same_step && ts.scan.as_ref() != Some(&found);
                if same_step {
                    ts.scan = Some(found);
                }
                changed
            };
            if changed {
                st_c.bump();
            }
        },
    );
}

fn get_adb(st: &Rc<UiState>) {
    let Some(app) = st.app.borrow().clone() else { return };
    {
        let mut ts = st.tour_state.borrow_mut();
        ts.getting_adb = true;
        ts.adb_error.clear();
    }
    st.bump();
    let st_c = st.clone();
    app.spawn_background(phone_app::download_adb, move |res| {
        {
            let mut ts = st_c.tour_state.borrow_mut();
            ts.getting_adb = false;
            ts.scan = None;
            ts.next_scan = None;
            ts.adb_error = res.err().unwrap_or_default();
        }
        st_c.bump();
    });
}

// ---------------------------------------------------------------------------
// Saber dónde quedó cada control
// ---------------------------------------------------------------------------

/// Oscurece y no deja pasar el clic: fuera del hueco no se toca nada sin querer.
struct Shade {
    style: creamui::core::Style,
    color: Color,
}

impl Widget for Shade {
    fn style(&self) -> creamui::core::Style {
        self.style.clone()
    }
    fn paint(&self, painter: &mut dyn Painter, rect: Rect) {
        painter.fill_rect(rect, self.color, 0.0);
    }
    fn children(&mut self) -> Vec<BoxedWidget> {
        Vec::new()
    }
    fn blocks_pointer(&self) -> bool {
        true
    }
}

struct Mark {
    style: creamui::core::Style,
    child: Option<BoxedWidget>,
    st: Rc<UiState>,
    target: Target,
}

impl Widget for Mark {
    fn style(&self) -> creamui::core::Style {
        self.style.clone()
    }
    fn paint(&self, _painter: &mut dyn Painter, _rect: Rect) {}
    fn children(&mut self) -> Vec<BoxedWidget> {
        self.child.take().into_iter().collect()
    }
    fn reports_layout(&self) -> bool {
        self.st.tour.peek().is_some()
    }
    fn on_layout(&self, rect: Rect) -> bool {
        let mut ts = self.st.tour_state.borrow_mut();
        let old = ts.rects.insert(self.target, rect);
        let moved = old.is_none_or(|o| {
            [o.x - rect.x, o.y - rect.y, o.width - rect.width, o.height - rect.height].iter().any(|d| d.abs() > 0.5)
        });
        moved && (self.target == Target::Card || self.st.tour.peek().and_then(Step::target) == Some(self.target))
    }
}

/// Envuelve un control para que la visita lo pueda señalar.
pub fn mark(st: &Rc<UiState>, target: Target, child: BoxedWidget) -> BoxedWidget {
    let style = Style { flex_shrink: 0.0, ..Default::default() };
    Box::new(Mark { style: style.into(), child: Some(child), st: st.clone(), target })
}

// ---------------------------------------------------------------------------
// Dibujo
// ---------------------------------------------------------------------------

fn absolute(r: Rect) -> Style {
    Style {
        position: Position::Absolute,
        inset: Edges {
            left: LengthPercentageAuto::Length(r.x),
            top: LengthPercentageAuto::Length(r.y),
            right: LengthPercentageAuto::Auto,
            bottom: LengthPercentageAuto::Auto,
        },
        size: LSize { width: Dimension::Length(r.width.max(0.0)), height: Dimension::Length(r.height.max(0.0)) },
        ..Default::default()
    }
}

/// El hueco sobre un control, recortado a lo que se ve. `None` si quedó todo fuera.
fn visible_hole(r: Rect, view: Size) -> Option<Rect> {
    let (top, bottom) = ((r.y - 5.0).max(BODY_TOP), (r.y + r.height + 5.0).min(view.height - BODY_BOTTOM));
    (bottom - top > 20.0).then_some(Rect { x: r.x - 5.0, y: top, width: r.width + 10.0, height: bottom - top })
}

/// Los cuatro rectángulos que rodean el hueco, sin superponerse.
fn around(hole: Rect, view: Size) -> [Rect; 4] {
    let (l, t) = (hole.x.clamp(0.0, view.width), hole.y.clamp(0.0, view.height));
    let r = (hole.x + hole.width).clamp(l, view.width);
    let b = (hole.y + hole.height).clamp(t, view.height);
    [
        Rect { x: 0.0, y: 0.0, width: view.width, height: t },
        Rect { x: 0.0, y: b, width: view.width, height: view.height - b },
        Rect { x: 0.0, y: t, width: l, height: b - t },
        Rect { x: r, y: t, width: view.width - r, height: b - t },
    ]
}

/// Dónde va la tarjeta: abajo, arriba o al costado de lo señalado, siempre entera en la ventana.
fn card_place(hole: Option<Rect>, card_h: f32, view: Size) -> (f32, f32) {
    let max_x = (view.width - CARD_W - GAP).max(GAP);
    let max_y = (view.height - card_h - GAP).max(GAP);
    let Some(h) = hole else {
        return (((view.width - CARD_W) / 2.0).max(GAP), ((view.height - card_h) / 2.0).max(GAP));
    };
    let x = (h.x + h.width - CARD_W).clamp(GAP, max_x);
    let y = h.y.clamp(GAP, max_y);
    if h.y + h.height + GAP + card_h <= view.height - GAP {
        (x, h.y + h.height + GAP)
    } else if h.y - GAP - card_h >= GAP {
        (x, h.y - GAP - card_h)
    } else if h.x - GAP - CARD_W >= GAP {
        (h.x - GAP - CARD_W, y)
    } else if h.x + h.width + GAP + CARD_W <= view.width - GAP {
        (h.x + h.width + GAP, y)
    } else {
        (max_x, max_y)
    }
}

/// La visita entera, para poner encima de todo. Vacío si no está en marcha.
pub fn layers(st: &Rc<UiState>, t: &UpliftoTokens, view: Size) -> Vec<BoxedWidget> {
    let Some(step) = st.tour.get() else { return Vec::new() };
    st.tour_view_h.set(view.height);
    let (hole, card_h) = {
        let ts = st.tour_state.borrow();
        let hole = step.target().and_then(|k| ts.rects.get(&k)).and_then(|r| visible_hole(*r, view));
        (hole, ts.rects.get(&Target::Card).map_or(240.0, |r| r.height))
    };
    let scrim = Color::rgba(0, 0, 0, if t.is_dark { 165 } else { 120 });
    let everything = Rect { x: 0.0, y: 0.0, width: view.width, height: view.height };
    let shades = hole.map_or_else(|| vec![everything], |h| around(h, view).to_vec());
    let mut out: Vec<BoxedWidget> = Vec::new();
    for shade in shades.into_iter().filter(|r| r.width > 0.0 && r.height > 0.0) {
        out.push(Box::new(Shade { style: absolute(shade).into(), color: scrim }));
    }
    if let Some(h) = hole {
        out.push(Box::new(RawView::new(absolute(h)).border(t.shu, 2.5).corner_radius(6.0)));
    }
    let (x, y) = card_place(hole, card_h, view);
    let place = Style {
        position: Position::Absolute,
        inset: Edges {
            left: LengthPercentageAuto::Length(x),
            top: LengthPercentageAuto::Length(y),
            right: LengthPercentageAuto::Auto,
            bottom: LengthPercentageAuto::Auto,
        },
        size: LSize { width: Dimension::Length(CARD_W.min(view.width - GAP * 2.0)), height: Dimension::Auto },
        ..Default::default()
    };
    out.push(Box::new(Mark {
        style: place.into(),
        child: Some(card(st, t, step)),
        st: st.clone(),
        target: Target::Card,
    }));
    out
}

fn card(st: &Rc<UiState>, t: &UpliftoTokens, step: Step) -> BoxedWidget {
    let (title, body) = content(st, t, step);
    let st_exit = st.clone();
    let head = Flex::row()
        .full_width()
        .min_width(0.0)
        .align(Align::Center)
        .child(Box::new(
            RawText::new(format!("Paso {} de {STEPS}", step.number()), t.ink_3, 12.0)
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .min_width(0.0),
        ))
        .child(button(ButtonVariant::Tertiary, "Salir", move || {
            st_exit.show_qr(false);
            go(&st_exit, None);
        }));
    let mut items: Vec<BoxedWidget> = vec![
        Box::new(head),
        Box::new(RawText::new(title, t.ink, 17.0).bold(true).width("100%").min_width(0.0)),
    ];
    items.extend(body);
    if step.target().is_some() {
        let st_skip = st.clone();
        items.push(Box::new(Flex::row().child(button(ButtonVariant::Tertiary, "Saltar este paso", move || {
            st_skip.show_qr(false);
            go(&st_skip, step.after());
        }))));
    }
    Box::new(
        Flex::column()
            .full_width()
            .min_width(0.0)
            .padding(16.0)
            .background(t.panel)
            .border(t.line_strong, 1.0)
            .corner_radius(6.0)
            .child(widgets::stack(items, 10.0)),
    )
}

fn button(variant: ButtonVariant, label: impl Into<String>, on_click: impl Fn() + 'static) -> BoxedWidget {
    Box::new(Button::styled(variant, ButtonSize::Sm, label.into(), ButtonState::Normal, on_click))
}

fn wide_button(variant: ButtonVariant, label: &str, on_click: impl Fn() + 'static) -> BoxedWidget {
    Box::new(Button::styled(variant, ButtonSize::Md, label, ButtonState::Normal, on_click).width("100%"))
}

fn content(st: &Rc<UiState>, t: &UpliftoTokens, step: Step) -> (String, Vec<BoxedWidget>) {
    let text = |txt: &str| -> BoxedWidget { Box::new(RawText::new(txt, t.ink, 13.0).width("100%").min_width(0.0)) };
    let goto = |to: Step| {
        let st = st.clone();
        move || go(&st, Some(to))
    };
    match step {
        Step::Ask => (
            "¿Ya tenés Mic Relay en el celular?".into(),
            vec![
                wide_button(ButtonVariant::Primary, "Sí, ya la tengo", goto(Step::OpenPhone)),
                text("Si todavía no, elegí cómo instalarla:"),
                wide_button(ButtonVariant::Secondary, "Con el cable USB", goto(Step::Usb)),
                wide_button(ButtonVariant::Secondary, "Sin cable (Android 11 o más nuevo)", goto(Step::Wireless)),
                wide_button(ButtonVariant::Secondary, "Bajarla yo desde el celular", goto(Step::Link)),
            ],
        ),
        Step::Usb => (
            "Instalar con el cable".into(),
            install_body(
                st,
                t,
                false,
                "1. En el celular: Ajustes, Acerca del teléfono, y tocá siete veces «Número de compilación».\n\
                 2. En Opciones de desarrollador, activá «Depuración USB».\n\
                 3. Conectá el cable.",
            ),
        ),
        Step::Wireless => (
            "Instalar sin cable".into(),
            install_body(
                st,
                t,
                true,
                "1. En el celular: Ajustes, Acerca del teléfono, y tocá siete veces «Número de compilación».\n\
                 2. En Opciones de desarrollador, activá «Depuración inalámbrica» y entrá ahí.\n\
                 3. Tocá «Vincular dispositivo con código QR» y apuntá a este código.",
            ),
        ),
        Step::Link => {
            let (st_copy, st_done) = (st.clone(), st.clone());
            (
                "Bajarla desde el celular".into(),
                vec![
                    text(
                        "Escaneá el código con la cámara, bajá el archivo que termina en .apk y abrilo. Si Android \
                         pregunta, permití instalar desde tu navegador.",
                    ),
                    widgets::qr_canvas(RELEASES_URL, 170.0),
                    Box::new(
                        Flex::row()
                            .full_width()
                            .min_width(0.0)
                            .wrap(Wrap::Wrap)
                            .gap(8.0)
                            .child(button(ButtonVariant::Primary, "Ya la instalé", move || {
                                phone_app::drop_saved();
                                go(&st_done, Some(Step::OpenPhone));
                            }))
                            .child(button(ButtonVariant::Secondary, "Copiar el link", move || {
                                st_copy.copy_to_clipboard(RELEASES_URL, "Link copiado")
                            }))
                            .child(button(ButtonVariant::Tertiary, "Volver", goto(Step::Ask))),
                    ),
                ],
            )
        }
        Step::OpenPhone => {
            let mut body = Vec::new();
            if st.tour_state.borrow().installed {
                body.push(widgets::status_text("ok", "○ La app ya quedó instalada en el celular.", t));
            }
            body.push(text("Tocá la fila «Teléfono» para abrirla."));
            ("Emparejá el celular".into(), body)
        }
        Step::ShowQr => ("Mostrá el código".into(), vec![text("Tocá «Mostrar QR para emparejar».")]),
        Step::ScanQr => (
            "Escanealo con el celular".into(),
            vec![
                text("Abrí Mic Relay en el celular, tocá «Escanear QR» y apuntá a este código. Sigo cuando se conecte."),
                widgets::note_text(
                    "Los dos tienen que estar en la misma red WiFi. Si Windows pregunta por el Firewall, permití las \
                     redes privadas.",
                    t,
                ),
            ],
        ),
        Step::Camera => ("Prendé la cámara".into(), vec![text(&power_text(st, "Cámara"))]),
        Step::Mic => ("Ahora el micrófono".into(), vec![text(&power_text(st, "Micrófono"))]),
        Step::Programs => ("Elegilos en tus programas".into(), programs(st, t)),
    }
}

fn power_text(st: &UiState, name: &str) -> String {
    if phone::is_connected(st) {
        format!("Tocá «Iniciar» en la fila {name}: el celular empieza a transmitir.")
    } else {
        format!("Tocá «Iniciar» en la fila {name} y después inicialo también en el celular.")
    }
}

/// Instalar por adb, con cable o sin él: lo que hay que hacer, lo que se ve ahora y el botón cuando se puede.
fn install_body(st: &Rc<UiState>, t: &UpliftoTokens, wireless: bool, how: &str) -> Vec<BoxedWidget> {
    let ts = st.tour_state.borrow();
    let mut out: Vec<BoxedWidget> = Vec::new();
    let status = |level: &str, msg: &str| widgets::status_text(level, msg, t);
    let st_back = st.clone();
    let back = button(ButtonVariant::Tertiary, "Volver", move || go(&st_back, Some(Step::Ask)));

    if ts.getting_adb {
        out.push(status("idle", "Bajando la herramienta de Google…"));
        return out;
    }
    if ts.scan == Some(AdbScan::NoAdb) {
        let st_get = st.clone();
        out.push(Box::new(
            RawText::new(
                "Para instalar desde la PC hace falta adb, una herramienta de Google que esta PC no tiene. Pesa unos \
                 8 MB. Al bajarla aceptás los términos del SDK de Android.",
                t.ink,
                13.0,
            )
            .width("100%")
            .min_width(0.0),
        ));
        if !ts.adb_error.is_empty() {
            out.push(status("error", &format!("× {}", ts.adb_error)));
        }
        out.push(Box::new(
            Flex::row()
                .gap(8.0)
                .child(button(ButtonVariant::Primary, "Bajarla de Google", move || get_adb(&st_get)))
                .child(back),
        ));
        return out;
    }

    let devices: Vec<AdbDevice> = match &ts.scan {
        Some(AdbScan::Devices(list)) => list.iter().filter(|d| d.is_wireless() == wireless).cloned().collect(),
        _ => Vec::new(),
    };
    let ready: Vec<_> = devices.iter().filter(|d| d.authorized).cloned().collect();
    let progress = st.phone_update.borrow().clone();
    if let Progress::Busy(msg) = &progress {
        out.push(status("idle", msg));
        return out;
    }
    if ready.is_empty() {
        out.push(Box::new(RawText::new(how, t.ink, 13.0).width("100%").min_width(0.0)));
        if let (true, Some(pair)) = (wireless, &ts.pair) {
            out.push(widgets::qr_canvas(&pair.qr(), 170.0));
        }
        out.push(if devices.is_empty() {
            status("idle", "Esperando al celular…")
        } else {
            status("warn", "△ Aceptá «Permitir depuración USB» en la pantalla del celular.")
        });
    } else {
        out.push(status("ok", "○ Celular encontrado."));
    }
    if let Progress::Failed(msg) = &progress {
        out.push(status("error", &format!("× {msg}")));
    }
    let mut row = Flex::row().full_width().min_width(0.0).wrap(Wrap::Wrap).gap(8.0);
    for dev in ready {
        let st_c = st.clone();
        row = row.child(button(ButtonVariant::Primary, format!("Instalar en {}", dev.model), move || {
            phone_update::install_by_adb(&st_c, dev.clone())
        }));
    }
    out.push(Box::new(row.child(back)));
    out
}

/// Lo que ven los otros programas, y lo que falta instalar en Windows para que lo vean.
fn programs(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    let row = |label: &str, name: &str, present: bool, url: &'static str, from: &str| -> BoxedWidget {
        let end: BoxedWidget = if present {
            Box::new(RawText::new(name, t.ink, 13.0).bold(true).flex_shrink(0.0))
        } else {
            let st = st.clone();
            button(ButtonVariant::Secondary, format!("Instalar {from}"), move || st.open_url(url))
        };
        widgets::form_row(label, end, None, t)
    };
    let cable = mic::find_cable(&st.devices.borrow()).is_some();
    let obs = video::vcam_available().0;
    let mut out: Vec<BoxedWidget> = vec![
        Box::new(
            RawText::new("En Discord, Meet o tus juegos, elegí:", t.ink, 13.0).width("100%").min_width(0.0),
        ),
        row("Micrófono", "CABLE Output", cable, VBCABLE_URL, "VB-Cable"),
        row("Cámara", "OBS Virtual Camera", obs, OBS_URL, "OBS Studio"),
    ];
    if !cable {
        out.push(widgets::note_text("Después de instalar VB-Cable, reiniciá la PC.", t));
    }
    let (st_ref, st_end) = (st.clone(), st.clone());
    let mut buttons = Flex::row().gap(8.0).child(button(ButtonVariant::Primary, "Listo", move || go(&st_end, None)));
    if !(cable && obs) {
        buttons = buttons.child(button(ButtonVariant::Tertiary, "Volver a revisar", move || st_ref.refresh_devices()));
    }
    out.push(Box::new(buttons));
    out.push(widgets::note_text("La visita queda en la fila Teléfono, en «Ver la visita guiada».", t));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Size = Size { width: 1080.0, height: 680.0 };

    #[test]
    fn avanza_con_lo_que_hace_la_persona() {
        let seen = Seen::default();
        assert_eq!(advance(Step::OpenPhone, seen), None);
        assert_eq!(advance(Step::OpenPhone, Seen { phone_open: true, ..seen }), Some(Step::ShowQr));
        let open = Seen { phone_open: true, ..seen };
        assert_eq!(advance(Step::ShowQr, Seen { qr_visible: true, ..open }), Some(Step::ScanQr));
        // Se venció el QR, o cerró la fila
        assert_eq!(advance(Step::ScanQr, open), Some(Step::ShowQr));
        assert_eq!(advance(Step::ShowQr, seen), Some(Step::OpenPhone));
        assert_eq!(advance(Step::ScanQr, Seen { paired_now: true, ..open }), Some(Step::Camera));
        assert_eq!(advance(Step::Camera, Seen { camera_on: true, ..seen }), Some(Step::Mic));
        assert_eq!(advance(Step::Mic, Seen { mic_on: true, ..seen }), Some(Step::Programs));
        // Instalando no se salta sola aunque haya otro teléfono conectado
        assert_eq!(advance(Step::Link, Seen { paired_now: true, ..seen }), None);
    }

    #[test]
    fn el_hueco_queda_libre_y_el_resto_tapado() {
        let hole = Rect { x: 700.0, y: 300.0, width: 100.0, height: 40.0 };
        let shades = around(hole, VIEW);
        let area: f32 = shades.iter().map(|r| r.width * r.height).sum();
        assert!((area - (1080.0 * 680.0 - 4000.0)).abs() < 1.0);
        assert!(shades.iter().all(|r| {
            r.x + r.width <= hole.x || r.x >= hole.x + hole.width || r.y + r.height <= hole.y || r.y >= hole.y + hole.height
        }));
    }

    #[test]
    fn se_desplaza_hasta_lo_que_senala() {
        let at = |y: f32, height: f32| Rect { x: 0.0, y, width: 100.0, height };
        assert_eq!(scroll_delta(at(200.0, 40.0), 480.0), 0.0);
        let below = at(700.0, 190.0);
        let moved = at(below.y - scroll_delta(below, 480.0), 190.0);
        assert_eq!(scroll_delta(moved, 480.0), 0.0);
        assert!(moved.y + 190.0 <= 480.0);
        assert!(scroll_delta(at(-30.0, 40.0), 480.0) < 0.0);
        assert!(visible_hole(below, Size { width: 700.0, height: 480.0 }).is_none());
    }

    #[test]
    fn la_tarjeta_no_tapa_lo_que_senala_ni_se_sale() {
        for y in [0.0, 80.0, 300.0, 600.0] {
            for (x, w, h) in [(620.0, 440.0, 62.0), (950.0, 92.0, 36.0), (640.0, 200.0, 200.0)] {
                let hole = Rect { x, y, width: w, height: h };
                let (cx, cy) = card_place(Some(hole), 230.0, VIEW);
                assert!(cx >= 0.0 && cx + CARD_W <= VIEW.width && cy >= 0.0 && cy + 230.0 <= VIEW.height);
                let apart = cx + CARD_W <= x || cx >= x + w || cy + 230.0 <= y || cy >= y + h;
                assert!(apart, "tapa el hueco {hole:?}");
            }
        }
    }
}
