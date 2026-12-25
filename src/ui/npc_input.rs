//! An NPC's number or text input (ZC_OPEN_EDITDLG, ZC_OPEN_EDITDLGSTR): a box of its own in the sys box frame with an
//! edit field and OK, opening at a place that depends only on the screen size, dragged by any part but those two.

use crate::render::{Gpu, Texture};
use crate::window::{Chrome, Frame};
use crate::{Layer, contains, offset, pickup};

const NUMBER_SIZE: [f32; 2] = [176.0, 46.0];
const TEXT_SIZE: [f32; 2] = [346.0, 46.0];
/// The number box's label, "Input number ".
const LABEL: &str = "Input number ";
const LABEL_AT: [f32; 2] = [15.0, 6.0];
const FIELD_AT: [f32; 2] = [15.0, 22.0];
const FIELD_HEIGHT: f32 = 16.0;
const NUMBER_FIELD: f32 = 99.0;
const TEXT_FIELD: f32 = 269.0;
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
/// Where the typed text starts in the field.
const TYPED_AT: [f32; 2] = [2.0, 1.0];
const NUMBER_OK: [f32; 2] = [121.0, 14.0];
const OK_SIZE: [f32; 2] = [42.0, 20.0];
const TEXT_OK: [f32; 2] = [291.0, 14.0];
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
}

impl Input {
    /// A number field starts with "0", a text field empty; it opens at `corner`.
    pub fn new(text: bool) -> Self {
        Self::at(text, corner(crate::screen()))
    }

    /// The same box opening under the say window at `say` (`say_size` big),
    /// anchored to it instead of to a fixed corner of the screen.
    pub fn under(text: bool, say: [f32; 2], say_size: [f32; 2]) -> Self {
        let size = if text { TEXT_SIZE } else { NUMBER_SIZE };
        Self::at(text, place_under(say, say_size, size, crate::screen()))
    }

    fn at(text: bool, place: [f32; 2]) -> Self {
        let mut frame = Frame::new(place, if text { TEXT_SIZE[0] } else { NUMBER_SIZE[0] });
        frame.open = true;
        Self { text, typed: if text { String::new() } else { "0".into() }, frame }
    }

    pub fn height(&self) -> f32 {
        self.size()[1]
    }

    /// Whether a press at `cursor` drags the box: on it, but not on the field or OK.
    pub fn grips(&self, cursor: [f32; 2]) -> bool {
        let Some(local) = self.frame.local(cursor, self.height()) else { return false };
        let field = [if self.text { TEXT_FIELD } else { NUMBER_FIELD }, FIELD_HEIGHT];
        !contains(FIELD_AT, field, local) && !contains(self.ok_at(), OK_SIZE, local)
    }

    fn size(&self) -> [f32; 2] {
        if self.text { TEXT_SIZE } else { NUMBER_SIZE }
    }

    /// OK's corner inside the box.
    fn ok_at(&self) -> [f32; 2] {
        if self.text { TEXT_OK } else { NUMBER_OK }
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

    /// What OK sends: nothing for an empty field (the box stays); a number read like `atoi`; text up to its first LF.
    pub fn answer(&self) -> Option<Answer> {
        if self.typed.is_empty() {
            return None;
        }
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
        let field = offset(corner, FIELD_AT);
        layer.sprites.push((&assets.field, field, [if self.text { TEXT_FIELD } else { NUMBER_FIELD }, FIELD_HEIGHT]));
        layer.texts.push((format!("{}_", self.typed), offset(field, TYPED_AT), [0, 0, 0]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers_like_atoi() {
        assert_eq!([atoi("-5"), atoi("12abc"), atoi("abc"), atoi("025")], [-5, 12, 0, 25]);
        // An empty field sends nothing; "0" as it opens sends 0.
        let mut input = Input::new(false);
        assert_eq!(input.answer(), Some(Answer::Number(0)));
        input.backspace();
        assert_eq!(input.answer(), None);
        input.type_text("12345678901234567890");
        assert_eq!(input.typed, "123456789012");
    }

    #[test]
    fn sends_text_up_to_its_first_line_break() {
        let mut input = Input::new(true);
        assert_eq!(input.answer(), None);
        input.typed = "one\ntwo".into();
        assert_eq!(input.answer(), Some(Answer::Text("one".into())));
    }

    #[test]
    fn opens_at_the_same_place_for_both() {
        assert_eq!(corner([1024.0, 768.0]), [392.0, 320.0]);
        assert_eq!(corner([800.0, 600.0]), [280.0, 250.0]);
        let screen = crate::screen();
        assert_eq!(Input::new(false).ok_on(), offset(corner(screen), [121.0, 14.0]));
        assert_eq!(Input::new(true).ok_on(), offset(corner(screen), [291.0, 14.0]));
    }

    #[test]
    fn opens_under_the_say_window_wherever_it_is() {
        // Centred dialog on a wide canvas: the text box hangs under it, aligned.
        assert_eq!(place_under([820.0, 100.0], [280.0, 180.0], TEXT_SIZE, [1920.0, 1080.0]), [820.0, 288.0]);
        assert_eq!(place_under([372.0, 100.0], [280.0, 180.0], TEXT_SIZE, [1024.0, 768.0]), [372.0, 288.0]);
        // Dialog dragged to the right edge: the wider box shifts left to stay whole.
        assert_eq!(place_under([900.0, 100.0], [280.0, 180.0], TEXT_SIZE, [1024.0, 768.0]), [678.0, 288.0]);
        // No room below: above the dialog instead of off the bottom.
        assert_eq!(place_under([372.0, 560.0], [280.0, 180.0], TEXT_SIZE, [1024.0, 768.0]), [372.0, 506.0]);
        // A grown say window (ZC_DIALOG_WINDOW_SIZE) pushes the box down with it.
        assert_eq!(place_under([372.0, 100.0], [400.0, 300.0], NUMBER_SIZE, [1024.0, 768.0]), [372.0, 408.0]);
    }

    #[test]
    fn field_typed_text_and_ok_stay_inside_the_box() {
        for (size, field_width, ok) in [(TEXT_SIZE, TEXT_FIELD, TEXT_OK), (NUMBER_SIZE, NUMBER_FIELD, NUMBER_OK)] {
            assert!(FIELD_AT[0] + field_width <= size[0]);
            assert!(FIELD_AT[1] + FIELD_HEIGHT <= size[1]);
            assert!(FIELD_AT[0] + TYPED_AT[0] < FIELD_AT[0] + field_width);
            assert!(FIELD_AT[1] + TYPED_AT[1] < FIELD_AT[1] + FIELD_HEIGHT);
            assert!(ok[0] + OK_SIZE[0] <= size[0]);
            assert!(ok[1] + OK_SIZE[1] <= size[1]);
        }
    }

    #[test]
    fn the_backing_covers_the_whole_interior_including_the_footer() {
        // Both boxes: the backing runs inside the 14 px frame edges to the
        // bottom frame piece, under the label, field and OK, so the
        // translucent sys box middle never shows as a strip (AGENTS.md).
        assert_eq!(backing_box(NUMBER_SIZE), [14.0, 14.0, 148.0, 18.0]);
        assert_eq!(backing_box(TEXT_SIZE), [14.0, 14.0, 318.0, 18.0]);
        for size in [NUMBER_SIZE, TEXT_SIZE] {
            let [x, y, width, height] = backing_box(size);
            assert_eq!((x + width, y + height), (size[0] - FRAME_EDGE, size[1] - FRAME_EDGE));
        }
    }

    #[test]
    fn dragged_by_any_part_but_the_field_and_ok() {
        let mut input = Input::new(false);
        let at = |local: [f32; 2]| offset(input.frame.position, local);
        assert!(input.grips(at([5.0, 5.0])));
        assert!(!input.grips(at([20.0, 25.0])), "the field");
        assert!(!input.grips(at([130.0, 20.0])), "OK");
        assert!(!input.grips(at([500.0, 500.0])));
        let from = at([5.0, 5.0]);
        input.frame.start_drag(from);
        input.frame.drag_to(offset(from, [30.0, -40.0]), input.height());
        assert!(input.frame.drop_drag());
        assert_eq!(input.frame.position, offset(corner(crate::screen()), [30.0, -40.0]));
        assert_eq!(input.ok_on(), offset(input.frame.position, [121.0, 14.0]));
    }
}
