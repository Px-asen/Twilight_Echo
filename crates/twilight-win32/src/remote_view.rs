//! A web page drawn by another process. The shell paints its latest picture like any other surface
//! and returns pointer, keyboard and input-method events, so pages clip, stack and move with the
//! interface on X11 and Wayland alike.
use crossbeam_channel::Sender;
use crate::webview_protocol::PageFrame;
use parking_lot::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub enabled: bool,
    pub selected: bool,
    pub heading: bool,
}
/// The options of a `<select>`; `anchor` is x, y, width and height in picture pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    pub anchor: [i32; 4],
    pub items: Vec<MenuItem>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub logo: bool,
}
impl Modifiers {
    fn mask(self) -> u32 {
        u32::from(self.shift) | u32::from(self.control) << 2 | u32::from(self.alt) << 3 | u32::from(self.logo) << 26
    }
}
/// Coordinates are picture pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Move { x: f64, y: f64, modifiers: Modifiers },
    Button { x: f64, y: f64, button: u8, down: bool, modifiers: Modifiers },
    /// Wheel steps; positive values scroll right and down.
    Wheel { x: f64, y: f64, dx: f64, dy: f64, modifiers: Modifiers },
    Leave,
    Key { keysym: u32, down: bool, modifiers: Modifiers },
    /// Finished input-method or pasted text.
    Commit(String),
    /// Text still being composed; the cursor counts characters.
    Preedit { text: String, cursor: u32 },
    Focus(bool),
    /// Keyboard traversal entered from the interface.
    FocusEdge { backward: bool },
    /// Asks for the selected text, answered through [`RemoteView::take_clipboard`].
    Copy,
    Choose(Option<u32>),
}

#[derive(Default)]
pub(crate) struct State {
    pub frame: Option<PageFrame>,
    pub cursor: String,
    pub editing: bool,
    pub caret: [i32; 4],
    pub menu: Option<Menu>,
    pub clipboard: Option<String>,
    pub size: (u32, u32, u32),
}
pub struct RemoteView {
    pub(crate) state: Mutex<State>,
    pub(crate) changed: tokio::sync::Notify,
    pub(crate) out: Sender<Vec<u8>>,
}
/// Reserved evaluation ids answered inside the host.
pub(crate) const EVAL_COPY: u32 = 1;

impl RemoteView {
    pub(crate) fn new(out: Sender<Vec<u8>>) -> Self {
        Self { state: Mutex::default(), changed: tokio::sync::Notify::new(), out }
    }
    /// The newest picture since the last call.
    pub fn take_frame(&self) -> Option<PageFrame> {
        self.state.lock().frame.take()
    }
    /// The CSS name of the cursor the page wants.
    pub fn cursor(&self) -> String {
        self.state.lock().cursor.clone()
    }
    /// An editable element is focused, so the input method applies.
    pub fn editing(&self) -> bool {
        self.state.lock().editing
    }
    /// The text caret in picture pixels.
    pub fn caret(&self) -> [i32; 4] {
        self.state.lock().caret
    }
    pub fn menu(&self) -> Option<Menu> {
        self.state.lock().menu.clone()
    }
    pub fn take_clipboard(&self) -> Option<String> {
        self.state.lock().clipboard.take()
    }
    /// Resolves after a new picture, menu, cursor or selection.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }
    /// Lays the page out in physical pixels; `scale` keeps its CSS size.
    pub fn resize(&self, width: u32, height: u32, scale: f32) {
        let size = (width.clamp(1, 8192), height.clamp(1, 8192), scale.max(0.25).to_bits());
        let mut state = self.state.lock();
        if state.size != size {
            state.size = size;
            let _ = self.out.send(Packet::new(b'Z').u32(size.0).u32(size.1).f64(f32::from_bits(size.2).into()).done());
        }
    }
    pub fn input(&self, input: Input) {
        let pointer = |kind: u8, x: f64, y: f64, modifiers: Modifiers| {
            Packet::new(b'P').u8(kind).f64(x).f64(y).u32(modifiers.mask())
        };
        let packet = match input {
            Input::Move { x, y, modifiers } => pointer(b'm', x, y, modifiers),
            Input::Button { x, y, button, down, modifiers } => {
                pointer(if down { b'd' } else { b'u' }, x, y, modifiers).u8(button)
            }
            Input::Wheel { x, y, dx, dy, modifiers } => pointer(b'w', x, y, modifiers).f64(dx).f64(dy),
            Input::Leave => pointer(b'l', -1., -1., Modifiers::default()),
            Input::Key { keysym, down, modifiers } => {
                Packet::new(b'k').u32(keysym).u32(modifiers.mask()).u8(down.into())
            }
            Input::Commit(text) => Packet::new(b't').text(&text),
            Input::Preedit { text, cursor } => Packet::new(b'p').text(&text).u32(cursor),
            Input::Focus(on) => Packet::new(b'f').u8(on.into()),
            Input::FocusEdge { backward } => {
                let modifiers = Modifiers { shift: backward, ..Default::default() };
                let _ = self.out.send(Packet::new(b'E').u32(0).text("document.activeElement?.blur()").done());
                let _ = self.out.send(Packet::new(b'f').u8(1).done());
                self.input(Input::Key { keysym: TAB, down: true, modifiers });
                return self.input(Input::Key { keysym: TAB, down: false, modifiers });
            }
            Input::Copy => Packet::new(b'E').u32(EVAL_COPY).text("String(getSelection())"),
            Input::Choose(item) => {
                self.state.lock().menu = None;
                Packet::new(b'o').u32(item.unwrap_or(u32::MAX))
            }
        };
        let _ = self.out.send(packet.done());
    }
}

const TAB: u32 = 0xff09;
/// The X11 keysym both GDK backends use, from the key's name and the character it typed.
pub fn keysym(name: &str, typed: Option<&str>) -> Option<u32> {
    Some(match name {
        "backspace" => 0xff08,
        "tab" => TAB,
        "enter" => 0xff0d,
        "escape" => 0xff1b,
        "home" => 0xff50,
        "left" => 0xff51,
        "up" => 0xff52,
        "right" => 0xff53,
        "down" => 0xff54,
        "pageup" => 0xff55,
        "pagedown" => 0xff56,
        "end" => 0xff57,
        "insert" => 0xff63,
        "delete" => 0xffff,
        "shift" => 0xffe1,
        "control" => 0xffe3,
        "alt" => 0xffe9,
        "space" => 0x20,
        _ => {
            if let Some(number) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok())
                && (1..=24).contains(&number)
            {
                return Some(0xffbe + number - 1);
            }
            let mut text = typed.filter(|t| !t.is_empty()).unwrap_or(name).chars();
            let (first, rest) = (text.next()?, text.next());
            if rest.is_some() || first.is_control() {
                return None;
            }
            match first as u32 {
                code @ (0x20..=0x7e | 0xa0..=0xff) => code,
                code => 0x0100_0000 | code,
            }
        }
    })
}

/// One message for the browser process.
pub(crate) struct Packet(Vec<u8>);
impl Packet {
    pub fn new(kind: u8) -> Self {
        Self(vec![0, 0, 0, 0, kind])
    }
    pub fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    pub fn u32(self, v: u32) -> Self {
        self.raw(&v.to_le_bytes())
    }
    pub fn f64(self, v: f64) -> Self {
        self.raw(&v.to_le_bytes())
    }
    pub fn text(self, v: &str) -> Self {
        self.u32(v.len() as u32).raw(v.as_bytes())
    }
    pub fn raw(mut self, v: &[u8]) -> Self {
        self.0.extend_from_slice(v);
        self
    }
    pub fn done(mut self) -> Vec<u8> {
        let len = (self.0.len() - 5) as u32;
        self.0[..4].copy_from_slice(&len.to_le_bytes());
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_follow_the_typed_character_and_named_keys_do_not() {
        assert_eq!(keysym("enter", Some("\n")), Some(0xff0d));
        assert_eq!(keysym("a", Some("A")), Some(0x41));
        assert_eq!(keysym("a", None), Some(0x61));
        assert_eq!(keysym("e", Some("é")), Some(0xe9));
        assert_eq!(keysym("s", Some("ß")), Some(0xdf));
        assert_eq!(keysym("x", Some("你")), Some(0x0100_4f60));
        assert_eq!(keysym("f5", None), Some(0xffc2));
        assert_eq!(keysym("f", None), Some(0x66));
        assert_eq!(keysym("volumeup", None), None);
    }
    #[test]
    fn a_page_is_resized_once_for_each_size() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let view = RemoteView::new(tx);
        view.resize(800, 600, 2.);
        view.resize(800, 600, 2.);
        view.resize(0, 600, 2.);
        let sent: Vec<_> = rx.try_iter().collect();
        assert_eq!(sent.len(), 2);
        assert_eq!((&sent[0][..5], u32::from_le_bytes(sent[1][5..9].try_into().unwrap())), (&[16, 0, 0, 0, b'Z'][..], 1));
    }
}
