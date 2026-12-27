//! Touch and keyboard input: long-press rows, row menus, carrying a row, the keyboard focus ring.

use super::*;

/// Whether the window is driven by touch (a later setting can force it on). On the desktop, setting the environment variable
/// TONESTRAND_TOUCH (to anything) makes it true, to try the touch layouts in pictures; nothing in the tests sets it.
pub fn touch() -> bool {
    static FORCED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(target_os = "android") || *FORCED.get_or_init(|| std::env::var_os("TONESTRAND_TOUCH").is_some())
}

/// What a row inside a scrolling list senses: on touch a plain drag must reach the scroll
/// area, so rows only click; on desktop they also drag (today's behaviour).
pub fn list_row_sense() -> egui::Sense {
    if touch() {
        egui::Sense::click()
    } else {
        egui::Sense::click_and_drag()
    }
}

/// A press-and-hold on a touch row: which row, where the finger went down, and whether the
/// row has been picked up since.
#[derive(Clone, Copy)]
struct Hold {
    row: egui::Id,
    start: egui::Pos2,
    carried: bool,
}

/// How far (points) the finger may move after the hold before the row is picked up.
const HOLD_SLOP: f32 = 8.0;

fn hold_key() -> egui::Id {
    egui::Id::unique("touch-row-hold")
}

/// Let a list row be picked up. Desktop: the usual drag payload. Touch: press and hold, then
/// move to pick the row up (the payload is set once); release without moving opens the row's
/// context menu (see [`row_menu`]).
pub fn row_payload<P: std::any::Any + Send + Sync>(resp: &egui::Response, payload: P) {
    if !touch() {
        resp.dnd_set_drag_payload(payload);
        return;
    }
    let ctx = &resp.ctx;
    if resp.long_touched() {
        if let Some(start) = ctx.input(|i| i.pointer.latest_pos()) {
            ctx.data_mut(|d| d.insert_temp(hold_key(), Hold { row: resp.id, start, carried: false }));
        }
        return;
    }
    let Some(mut hold) = ctx.data(|d| d.get_temp::<Hold>(hold_key())).filter(|h| h.row == resp.id) else {
        return;
    };
    let (down, pos) = ctx.input(|i| (i.pointer.any_down(), i.pointer.latest_pos()));
    if !down {
        ctx.data_mut(|d| d.remove::<Hold>(hold_key()));
        if !hold.carried {
            // Let go without moving: what a right-click opens on desktop.
            open_menu_at(ctx, resp.id, hold.start);
        }
    } else if !hold.carried && pos.is_some_and(|p| p.distance(hold.start) > HOLD_SLOP) {
        hold.carried = true;
        egui::DragAndDrop::set_payload(ctx, payload);
        ctx.data_mut(|d| d.insert_temp(hold_key(), hold));
    }
}

/// Where a long-press menu opens for the row `id` (the finger's first place), kept until the menu closes.
fn menu_at_key(id: egui::Id) -> egui::Id {
    id.with("touch-menu-at")
}

/// Open the context menu `response.context_menu` draws, for the row `id`, at `pos`.
fn open_menu_at(ctx: &egui::Context, id: egui::Id, pos: egui::Pos2) {
    // egui opens its own context menu on a long press at once; here it opens when the finger is lifted, where it went
    // down: the popup is opened by the id `Popup::context_menu` uses for this row, and `row_menu` anchors it at `pos`.
    ctx.data_mut(|d| d.insert_temp(menu_at_key(id), pos));
    egui::Popup::open_id(ctx, id.with("popup"));
    ctx.request_repaint();
}

/// A row's context menu. Desktop: as `Response::context_menu`. Touch: egui would open it the
/// moment the hold starts; here it opens on release without moving (or never, once the row
/// is being carried).
pub fn row_menu(resp: &egui::Response, add_contents: impl FnOnce(&mut egui::Ui)) {
    if touch() && (resp.long_touched() || carrying(&resp.ctx)) {
        return;
    }
    let mut popup = egui::Popup::context_menu(resp);
    if touch() {
        let key = menu_at_key(resp.id);
        if egui::Popup::is_id_open(&resp.ctx, egui::Popup::default_response_id(resp)) {
            if let Some(pos) = resp.ctx.data(|d| d.get_temp::<egui::Pos2>(key)) {
                popup = popup.at_position(pos);
            }
        } else {
            resp.ctx.data_mut(|d| d.remove::<egui::Pos2>(key));
        }
    }
    popup.show(add_contents);
}

/// True on touch while a row is being carried: lists must not scroll then. Also drops a
/// payload (and hold) left over when no finger is down (focus lost, row gone).
pub fn carrying(ctx: &egui::Context) -> bool {
    if !touch() {
        return false;
    }
    let (down, released) = ctx.input(|i| (i.pointer.any_down(), i.pointer.any_released()));
    if !down && !released {
        if egui::DragAndDrop::has_any_payload(ctx) {
            egui::DragAndDrop::clear_payload(ctx);
        }
        ctx.data_mut(|d| d.remove::<Hold>(hold_key()));
    }
    egui::DragAndDrop::has_any_payload(ctx)
}

/// Whether the person is moving around with the keyboard (set by Tab or an arrow key, cleared by a mouse click):
/// a focus ring is drawn only then, so clicking does not leave rings behind.
pub fn track_keyboard_nav(ctx: &egui::Context) {
    use egui::Key;
    let (keys, click) = ctx.input(|i| {
        (
            [Key::Tab, Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::Home, Key::End]
                .iter()
                .any(|k| i.key_pressed(*k)),
            i.pointer.any_pressed(),
        )
    });
    let id = egui::Id::unique("keyboard-nav");
    if click {
        ctx.data_mut(|d| d.insert_temp(id, false));
    } else if keys {
        ctx.data_mut(|d| d.insert_temp(id, true));
    }
}

/// Whether the last thing the person did was press a navigation key.
pub fn keyboard_nav(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("keyboard-nav"))).unwrap_or(false)
}

/// A ring around a widget that is drawn by hand, when it has the keyboard focus and the person is using the
/// keyboard. Widgets egui draws itself show their own focus.
pub fn focus_ring(ui: &egui::Ui, resp: &egui::Response, radius: u8) {
    if resp.has_focus() && keyboard_nav(ui.ctx()) {
        ui.painter().rect_stroke(
            resp.rect.expand(2.0),
            CornerRadius::same(radius),
            Stroke::new(2.0_f32, accent()),
            egui::StrokeKind::Outside,
        );
    }
}

/// Which ways a scroll area may be moved by dragging its contents: always, except while a row is being carried on touch.
/// (egui 0.38 turns this on by itself only when a touch screen has been seen; the lists here always had it.)
pub fn drag_scroll_source(ctx: &egui::Context) -> egui::containers::scroll_area::ScrollSource {
    let drag =
        if carrying(ctx) { egui::containers::scroll_area::DragScroll::Never } else { egui::containers::scroll_area::DragScroll::Always };
    egui::scroll_area::ScrollSource { drag, ..Default::default() }
}
