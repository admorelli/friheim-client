//! An NPC's number or text input (ZC_OPEN_EDITDLG, ZC_OPEN_EDITDLGSTR): a box of its own in the sys box frame with an
//! edit field and OK, as wide as the say window it answers (280 px on its own), dragged by any part but those two.

use crate::render::{Gpu, Texture};
use crate::window::{Chrome, Frame};
use crate::{Layer, contains, offset, pickup};

/// The say window's default width: an input on its own is this wide, and one
/// under a say window takes that window's width, grown or not, so the two
/// boxes share both edges instead of the input sticking out past the dialog.
const DEFAULT_WIDTH: f32 = 280.0;
/// Tall enough for the field and OK to sit inside the opaque backing (the
/// frame's 14 px edges leave 26/34 px of interior), centred on each other:
/// the old 46 px box left both crossing the backing's bottom edge, over the
/// translucent sys box middle, with OK 6 px above the field's centre.
const TEXT_HEIGHT: f32 = 54.0;
const NUMBER_HEIGHT: f32 = 62.0;
/// The number box's label, "Input number ".
const LABEL: &str = "Input number ";
const LABEL_AT: [f32; 2] = [15.0, 14.0];
const FIELD_X: f32 = 15.0;
const FIELD_HEIGHT: f32 = 16.0;
/// Between the field and OK, and OK's margin from the right edge.
const FIELD_GAP: f32 = 7.0;
const OK_RIGHT: f32 = 13.0;
const FIELD_FILL: [u8; 4] = [0xE8, 0xE8, 0xE8, 0xFF];
/// The opaque backing inside the frame's 14 px edges, behind the label, field
/// and OK: the sys box's middle is the chrome's translucent panel body, so
/// without it the strips around the field showed the ground through the box.
/// Same rule as the NPC dialog and menu footers (see AGENTS.md).
const BACKING_FILL: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];
const FRAME_EDGE: f32 = 14.0;

/// The backing inside the frame's edges for a box `size` big: it covers the
/// whole interior, footer included, so no translucent strip is left exposed.
fn backing_box(size: [f32; 2]) -> [f32; 4] {
    [FRAME_EDGE, FRAME_EDGE, size[0] - 2.0 * FRAME_EDGE, size[1] - 2.0 * FRAME_EDGE]
}
/// Where the typed text starts in the field: a pixel up, because the bundled
/// face's line box is taller than the field and its glyphs sit low in it —
/// at +1 the typed name hung below the field's grey fill.
const TYPED_AT: [f32; 2] = [2.0, -1.0];
const OK_SIZE: [f32; 2] = [42.0, 20.0];

/// The box's size for a `text` or number field `width` wide.
fn size_for(text: bool, width: f32) -> [f32; 2] {
    [width, if text { TEXT_HEIGHT } else { NUMBER_HEIGHT }]
}

/// The field's corner inside the box: under the number label, centred with OK.
fn field_at(text: bool) -> [f32; 2] {
    [FIELD_X, if text { 20.0 } else { 28.0 }]
}

/// The field's width in a box `width` wide: up to OK, less the gap.
fn field_width(width: f32) -> f32 {
    width - FIELD_X - FIELD_GAP - OK_SIZE[0] - OK_RIGHT
}

/// OK's corner inside a box `width` wide, centred on the field.
fn ok_at(text: bool, width: f32) -> [f32; 2] {
    [width - OK_RIGHT - OK_SIZE[0], field_at(text)[1] + (FIELD_HEIGHT - OK_SIZE[1]) / 2.0]
}
// ponytail: 12 and 70 characters until the game's limits are checked.
const NUMBER_LENGTH: usize = 12;
const TEXT_LENGTH: usize = 70;

/// Where both boxes open at this screen size, each time: (392, 320) at 1024×768.
/// Only for an input with no say window over it; with one, `place_under` anchors it.
pub fn corner(screen: [f32; 2]) -> [f32; 2] {
    [((screen[0] - 640.0) / 2.0 + 200.0).floor(), (200.0 * screen[1] / 480.0).floor()]
}

/// The gap between the say window and the input box under it.
const UNDER_GAP: f32 = 8.0;

/// Where a box `size` big opens under the say window at `say` (itself
/// `say_size` big) on a `screen`: left edges aligned, just below it, so
/// dialog and input stay together wherever the dialog was left and at
/// any resolution. Kept whole on screen: shifted left at the right edge,
/// and above the say window when there is no room below.
pub fn place_under(say: [f32; 2], say_size: [f32; 2], size: [f32; 2], screen: [f32; 2]) -> [f32; 2] {
    let x = say[0].clamp(0.0, (screen[0] - size[0]).max(0.0));
    let below = say[1] + say_size[1] + UNDER_GAP;
    let y = if below + size[1] <= screen[1] { below } else { say[1] - UNDER_GAP - size[1] };
    [x, y.clamp(0.0, (screen[1] - size[1]).max(0.0))]
}

/// A number as C's `atoi` reads it: an optional `-` and the digits up to the first other character, wrapping
/// rather than checking the range ("12abc" is 12, "abc" is 0).
pub fn atoi(text: &str) -> i32 {
    let text = text.trim_start();
    let (negative, digits) = text.strip_prefix('-').map_or((false, text.strip_prefix('+').unwrap_or(text)), |rest| (true, rest));
    let value = digits.chars().map_while(|character| character.to_digit(10)).fold(0i32, |value, digit| value.wrapping_mul(10).wrapping_add(digit as i32));
    if negative { value.wrapping_neg() } else { value }
}

/// Whether an input packet opens its box. A visible NPC always can; so
/// can the NPC whose dialogue is already open, even when that NPC is a
/// hidden script with no unit in view (Friheim's @ah broker is class -1
/// and answers from anywhere). A text input for id 0 keeps its old
/// standalone behaviour. Without the dialogue case the script waits for
/// an answer to a box the player never sees, so the talk looks crashed.
pub fn opens(npc: u32, text: bool, in_view: bool, dialog_npc: Option<u32>) -> bool {
    in_view || dialog_npc == Some(npc) || (text && npc == 0)
}

/// Whether OK may send the answer: the same NPCs `opens` admitted. The
/// hidden @ah broker is never in view, so gating the send on view alone
/// would drop the answer even after the box opened.
pub fn submits(npc: u32, text: bool, in_view: bool, dialog_npc: Option<u32>) -> bool {
    opens(npc, text, in_view, dialog_npc)
}

/// What OK sends.
#[derive(Debug, PartialEq)]
pub enum Answer {
    Number(i32),
    Text(String),
}

/// The field's fill and the box's opaque backing.
pub struct Assets {
    field: Texture,
    backing: Texture,
}

impl Assets {
    pub fn load(gpu: &Gpu) -> Self {
        Self { field: gpu.solid(FIELD_FILL), backing: gpu.solid(BACKING_FILL) }
    }
}

/// The box: a text or number field and what's typed in it, and where it is.
pub struct Input {
    pub text: bool,
    pub typed: String,
    pub frame: Frame,
    width: f32,
}

impl Input {
    /// A number field starts with "0", a text field empty; it opens at `corner`.
    pub fn new(text: bool) -> Self {
        Self::at(text, DEFAULT_WIDTH, corner(crate::screen()))
    }

    /// The same box opening under the say window at `say` (`say_size` big),
    /// anchored to it and as wide as it is, instead of a fixed screen corner
    /// at a width of its own.
    pub fn under(text: bool, say: [f32; 2], say_size: [f32; 2]) -> Self {
        let screen = crate::screen();
        let width = say_size[0].clamp(DEFAULT_WIDTH, screen[0].max(DEFAULT_WIDTH));
        Self::at(text, width, place_under(say, say_size, size_for(text, width), screen))
    }

    fn at(text: bool, width: f32, place: [f32; 2]) -> Self {
        let mut frame = Frame::new(place, width);
        frame.open = true;
        Self { text, typed: if text { String::new() } else { "0".into() }, frame, width }
    }

    pub fn height(&self) -> f32 {
        self.size()[1]
    }

    /// Whether a press at `cursor` drags the box: on it, but not on the field or OK.
    pub fn grips(&self, cursor: [f32; 2]) -> bool {
        let Some(local) = self.frame.local(cursor, self.height()) else { return false };
        let field = [field_width(self.width), FIELD_HEIGHT];
        !contains(field_at(self.text), field, local) && !contains(self.ok_at(), OK_SIZE, local)
    }

    fn size(&self) -> [f32; 2] {
        size_for(self.text, self.width)
    }

    /// OK's corner inside the box.
    fn ok_at(&self) -> [f32; 2] {
        ok_at(self.text, self.width)
    }

    /// OK's corner on screen.
    pub fn ok_on(&self) -> [f32; 2] {
        self.frame.at(self.ok_at())
    }

    pub fn contains(&self, cursor: [f32; 2]) -> bool {
        self.frame.local(cursor, self.height()).is_some()
    }

    /// Typed characters, up to the field's length.
    pub fn type_text(&mut self, text: &str) {
        let room = if self.text { TEXT_LENGTH } else { NUMBER_LENGTH }.saturating_sub(self.typed.chars().count());
        self.typed.extend(text.chars().filter(|character| !character.is_control()).take(room));
    }

    pub fn backspace(&mut self) {
        self.typed.pop();
    }

    /// What OK sends: a number read like `atoi` (an emptied number field
    /// is 0), and text up to its first LF. Empty text is a real answer,
    /// not a refusal: scripts ask for it ("leave empty to browse"), and
    /// rAthena accepts the one-byte NUL string and continues the script.
    /// Refusing it left the Auction House blank search stuck on the box.
    pub fn answer(&self) -> Option<Answer> {
        Some(if self.text { Answer::Text(self.typed.split('\n').next().unwrap_or_default().to_owned()) } else { Answer::Number(atoi(&self.typed)) })
    }

    /// The frame, the number box's label and the field with what's typed and the caret; OK is the caller's.
    pub fn draw<'a>(&self, layer: &mut Layer<'a>, chrome: &'a Chrome, frame: &'a pickup::Assets, assets: &'a Assets) {
        let corner = self.frame.position;
        let [width, height] = self.size();
        pickup::draw_sysbox(layer, chrome, frame, [corner[0], corner[1], width, height]);
        let [backing_x, backing_y, backing_width, backing_height] = backing_box([width, height]);
        layer.sprites.push((&assets.backing, offset(corner, [backing_x, backing_y]), [backing_width, backing_height]));
        if !self.text {
            layer.texts.push((LABEL.to_owned(), offset(corner, LABEL_AT), [0, 0, 0]));
        }
        let field = offset(corner, field_at(self.text));
        layer.sprites.push((&assets.field, field, [field_width(width), FIELD_HEIGHT]));
        layer.texts.push((format!("{}_", self.typed), offset(field, TYPED_AT), [0, 0, 0]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers_like_atoi() {
        assert_eq!([atoi("-5"), atoi("12abc"), atoi("abc"), atoi("025")], [-5, 12, 0, 25]);
        // "0" as it opens sends 0; emptied, it still sends atoi("") = 0.
        let mut input = Input::new(false);
        assert_eq!(input.answer(), Some(Answer::Number(0)));
        input.backspace();
        assert_eq!(input.answer(), Some(Answer::Number(0)));
        input.type_text("12345678901234567890");
        assert_eq!(input.typed, "123456789012");
    }

    #[test]
    fn sends_text_up_to_its_first_line_break() {
        let mut input = Input::new(true);
        // Blank is an answer: the Auction House search says to leave it
        // empty to browse, so OK must send "" and let the script run.
        assert_eq!(input.answer(), Some(Answer::Text(String::new())));
        input.typed = "one\ntwo".into();
        assert_eq!(input.answer(), Some(Answer::Text("one".into())));
    }

    #[test]
    fn hidden_dialogue_npc_input_opens_and_submits() {
        // Friheim @ah: hidden class -1 broker, never a unit in view, but
        // its dialogue (say/menu) is already open for that NPC id.
        assert!(opens(4242, true, false, Some(4242)));
        assert!(submits(4242, true, false, Some(4242)));
        assert!(opens(4242, false, false, Some(4242)), "quantity/price inputs too");
        assert!(submits(4242, false, false, Some(4242)));
        // A stray input for some other unseen NPC still opens nothing.
        assert!(!opens(4242, true, false, Some(7)));
        assert!(!opens(4242, false, false, None));
        // Visible NPCs and standalone text id 0 keep working.
        assert!(opens(4242, false, true, None));
        assert!(opens(0, true, false, None));
        assert!(!opens(0, false, false, None));
    }

    #[test]
    fn opens_at_the_same_place_for_both() {
        assert_eq!(corner([1024.0, 768.0]), [392.0, 320.0]);
        assert_eq!(corner([800.0, 600.0]), [280.0, 250.0]);
        let screen = crate::screen();
        assert_eq!(Input::new(false).ok_on(), offset(corner(screen), [225.0, 26.0]));
        assert_eq!(Input::new(true).ok_on(), offset(corner(screen), [225.0, 18.0]));
    }

    #[test]
    fn opens_under_the_say_window_wherever_it_is() {
        // Centred dialog on a wide canvas: the text box hangs under it, aligned.
        assert_eq!(place_under([820.0, 100.0], [280.0, 180.0], size_for(true, 280.0), [1920.0, 1080.0]), [820.0, 288.0]);
        assert_eq!(place_under([372.0, 100.0], [280.0, 180.0], size_for(true, 280.0), [1024.0, 768.0]), [372.0, 288.0]);
        // Dialog dragged to the right edge: the box shifts left to stay whole.
        assert_eq!(place_under([900.0, 100.0], [280.0, 180.0], size_for(true, 280.0), [1024.0, 768.0]), [744.0, 288.0]);
        // No room below: above the dialog instead of off the bottom.
        assert_eq!(place_under([372.0, 560.0], [280.0, 180.0], size_for(true, 280.0), [1024.0, 768.0]), [372.0, 498.0]);
        // A grown say window (ZC_DIALOG_WINDOW_SIZE) pushes the box down with it,
        // and the box takes its width (the Eden group-name box did not).
        assert_eq!(place_under([372.0, 100.0], [400.0, 300.0], size_for(false, 400.0), [1024.0, 768.0]), [372.0, 408.0]);
        assert_eq!(Input::under(true, [372.0, 100.0], [346.0, 180.0]).size(), [346.0, TEXT_HEIGHT]);
        assert_eq!(Input::under(false, [372.0, 100.0], [280.0, 180.0]).size(), [280.0, NUMBER_HEIGHT]);
    }

    #[test]
    fn field_typed_text_and_ok_stay_inside_the_box() {
        // At the dialog's width, a grown dialog's, and wider: the field ends
        // before OK, OK ends inside the right edge, and the two are centred
        // on each other (OK sat 6 px above the field in the old box).
        for text in [true, false] {
            for width in [280.0, 346.0, 400.0] {
                let size = size_for(text, width);
                let field = field_at(text);
                let ok = ok_at(text, width);
                assert_eq!(field[0] + field_width(width) + FIELD_GAP, ok[0]);
                assert_eq!(ok[0] + OK_SIZE[0] + OK_RIGHT, width);
                assert_eq!(field[1] + FIELD_HEIGHT / 2.0, ok[1] + OK_SIZE[1] / 2.0);
                assert!(field[1] + TYPED_AT[1] < field[1] + FIELD_HEIGHT);
                assert!(ok[1] + OK_SIZE[1] <= size[1]);
            }
        }
    }

    #[test]
    fn the_backing_covers_the_whole_interior_including_the_footer() {
        // Both boxes: the backing runs inside the 14 px frame edges to the
        // bottom frame piece, under the label, field and OK, so the
        // translucent sys box middle never shows as a strip (AGENTS.md).
        assert_eq!(backing_box(size_for(false, 280.0)), [14.0, 14.0, 252.0, 34.0]);
        assert_eq!(backing_box(size_for(true, 346.0)), [14.0, 14.0, 318.0, 26.0]);
        for text in [true, false] {
            for width in [280.0, 346.0, 400.0] {
                let size = size_for(text, width);
                let [x, y, backing_width, backing_height] = backing_box(size);
                assert_eq!((x + backing_width, y + backing_height), (size[0] - FRAME_EDGE, size[1] - FRAME_EDGE));
                // The field and OK lie wholly on the backing, footer included:
                // neither crosses its bottom edge onto the translucent middle.
                let field = field_at(text);
                let ok = ok_at(text, width);
                assert!(field[1] >= y && field[1] + FIELD_HEIGHT <= y + backing_height);
                assert!(ok[1] >= y && ok[1] + OK_SIZE[1] <= y + backing_height);
            }
        }
    }

    #[test]
    fn dragged_by_any_part_but_the_field_and_ok() {
        let mut input = Input::new(false);
        let at = |local: [f32; 2]| offset(input.frame.position, local);
        assert!(input.grips(at([5.0, 5.0])));
        assert!(!input.grips(at([20.0, 35.0])), "the field");
        assert!(!input.grips(at([235.0, 35.0])), "OK");
        assert!(!input.grips(at([500.0, 500.0])));
        let from = at([5.0, 5.0]);
        input.frame.start_drag(from);
        input.frame.drag_to(offset(from, [30.0, -40.0]), input.height());
        assert!(input.frame.drop_drag());
        assert_eq!(input.frame.position, offset(corner(crate::screen()), [30.0, -40.0]));
        assert_eq!(input.ok_on(), offset(input.frame.position, [225.0, 26.0]));
    }
}
