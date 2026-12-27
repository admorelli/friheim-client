//! The Friheim Auction House window: Browse/Search, Sell, Buy Orders,
//! Mine, Claims and History in one graphical window.
//!
//! Protocol v1 (private packets CZ 0x0F01 / ZC 0x0F02): the window only
//! sends tab-separated intents; the server script re-validates items,
//! zeny, escrow, fees and limits and answers with BEGIN/ROW/END data
//! lines. Nothing Auction House reaches the chat window. The server is
//! authoritative: a row here is a snapshot, never a promise, and every
//! action's reply is a fresh snapshot with a status line.

use rustnarok_client::text::Font;

use crate::shop::group;
use crate::window::{Chrome, Frame, TITLE_HEIGHT, TitleHit};
use crate::{Layer, contains, screen};

pub const WIDTH: f32 = 640.0;
pub const HEIGHT: f32 = 430.0;
/// The opaque footer strip (status line) along the bottom.
const FOOTER: f32 = 29.0;
const TABS: [&str; 6] = ["Browse", "Sell", "Buy Orders", "Mine", "Claims", "History"];
const TAB_VERBS: [&str; 6] = ["browse", "sell", "orders", "mine", "claims", "history"];
const TAB_Y: f32 = TITLE_HEIGHT + 4.0;
const TAB_H: f32 = 20.0;
const FIELD_Y: f32 = TAB_Y + TAB_H + 16.0;
const FIELD_H: f32 = 18.0;
const LIST_Y: f32 = FIELD_Y + FIELD_H + 22.0;
const ROW_H: f32 = 18.0;
const VISIBLE: usize = 13;
const TEXT: [u8; 3] = [0, 0, 0];
const MUTED: [u8; 3] = [0x55, 0x55, 0x55];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Browse,
    Sell,
    Orders,
    Mine,
    Claims,
    History,
}

impl Tab {
    fn index(self) -> usize {
        match self {
            Tab::Browse => 0,
            Tab::Sell => 1,
            Tab::Orders => 2,
            Tab::Mine => 3,
            Tab::Claims => 4,
            Tab::History => 5,
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "browse" => Some(Tab::Browse),
            "sell" => Some(Tab::Sell),
            "orders" => Some(Tab::Orders),
            "mine" => Some(Tab::Mine),
            "claims" => Some(Tab::Claims),
            "history" => Some(Tab::History),
            _ => None,
        }
    }

    /// The intent that loads this tab's snapshot.
    pub fn load_intent(self, search: &str) -> String {
        match self {
            Tab::Browse if !search.trim().is_empty() => format!("browse\t{}", search.trim()),
            tab => TAB_VERBS[tab.index()].to_owned(),
        }
    }
}

/// One server row: `ROW kind id item_id name amount price extra refine`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: String,
    pub id: u64,
    pub item_id: u32,
    pub name: String,
    pub amount: u64,
    pub price: u64,
    pub extra: String,
    pub refine: u32,
}

impl Row {
    fn parse(fields: &[&str]) -> Option<Self> {
        if fields.len() < 9 || fields[0] != "ROW" {
            return None;
        }
        Some(Self {
            kind: fields[1].to_owned(),
            id: fields[2].parse().ok()?,
            item_id: fields[3].parse().ok()?,
            name: fields[4].to_owned(),
            amount: fields[5].parse().unwrap_or(0),
            price: fields[6].parse().unwrap_or(0),
            extra: fields[7].to_owned(),
            refine: fields[8].parse().unwrap_or(0),
        })
    }

    fn label(&self) -> String {
        if self.refine > 0 { format!("+{} {}", self.refine, self.name) } else { self.name.clone() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Search,
    Item,
    Qty,
    Price,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Hit {
    Title(TitleHit),
    Tab(usize),
    Field(Field),
    Row(usize),
    Primary,
    Secondary,
    Refresh,
    ScrollUp,
    ScrollDown,
    Window,
}

pub struct Window {
    pub frame: Frame,
    pub tab: Tab,
    pub rows: Vec<Row>,
    pub status: String,
    pub selected: Option<usize>,
    scroll: usize,
    pub focus: Option<Field>,
    pub search: String,
    pub item: String,
    pub qty: String,
    pub price: String,
}

impl Default for Window {
    fn default() -> Self {
        let [width, height] = screen();
        Self {
            frame: Frame::new([((width - WIDTH) / 2.0).max(0.0).floor(), ((height - HEIGHT) / 2.0).max(0.0).floor()], WIDTH),
            tab: Tab::Browse,
            rows: Vec::new(),
            status: "Loading...".to_owned(),
            selected: None,
            scroll: 0,
            focus: None,
            search: String::new(),
            item: String::new(),
            qty: "1".to_owned(),
            price: String::new(),
        }
    }
}

impl Window {
    /// The footer strip's box inside the window: opaque, full width, and
    /// the last thing drawn over the translucent body (no see-through
    /// strip under the status line — the Friheim footer rule).
    pub fn footer_box() -> [f32; 4] {
        [0.0, HEIGHT - FOOTER, WIDTH, FOOTER]
    }

    /// One ZC data line. BEGIN opens the window on that tab with a fresh
    /// snapshot; ROW appends; END is a no-op marker.
    pub fn apply_line(&mut self, line: &str) {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.first().copied() {
            Some("BEGIN") if fields.len() >= 3 => {
                if let Some(tab) = Tab::from_name(fields[1]) {
                    self.tab = tab;
                }
                self.status = fields[2].to_owned();
                self.rows.clear();
                self.selected = None;
                self.scroll = 0;
                self.frame.open = true;
                self.frame.minimized = false;
            }
            Some("ROW") => {
                if let Some(row) = Row::parse(&fields) {
                    self.rows.push(row);
                }
            }
            _ => {}
        }
    }

    fn fields(&self) -> Vec<(Field, &'static str, [f32; 2], f32)> {
        // (field, label, corner, width); labels sit above the boxes.
        match self.tab {
            Tab::Browse => vec![(Field::Search, "Search name or item ID", [8.0, FIELD_Y], 300.0), (Field::Qty, "Qty", [316.0, FIELD_Y], 64.0)],
            Tab::Sell => vec![(Field::Qty, "Qty", [8.0, FIELD_Y], 64.0), (Field::Price, "Price each (z)", [80.0, FIELD_Y], 130.0)],
            Tab::Orders => vec![
                (Field::Item, "Item ID (new order)", [8.0, FIELD_Y], 130.0),
                (Field::Qty, "Qty", [146.0, FIELD_Y], 64.0),
                (Field::Price, "Price each (z)", [218.0, FIELD_Y], 130.0),
            ],
            _ => vec![],
        }
    }

    fn field_text(&self, field: Field) -> &str {
        match field {
            Field::Search => &self.search,
            Field::Item => &self.item,
            Field::Qty => &self.qty,
            Field::Price => &self.price,
        }
    }

    fn primary_label(&self) -> Option<&'static str> {
        match self.tab {
            Tab::Browse => Some("Buy"),
            Tab::Sell => Some("List item"),
            Tab::Orders => Some("Sell / Create"),
            Tab::Mine => Some("Cancel listing"),
            Tab::Claims => Some("Claim"),
            Tab::History => None,
        }
    }

    fn secondary_label(&self) -> Option<&'static str> {
        match self.tab {
            Tab::Browse => Some("Search"),
            Tab::Orders => Some("Cancel order"),
            Tab::Claims => Some("Claim all"),
            _ => None,
        }
    }

    fn primary_box() -> ([f32; 2], f32) {
        ([WIDTH - 252.0, FIELD_Y - 1.0], 120.0)
    }

    fn secondary_box() -> ([f32; 2], f32) {
        ([WIDTH - 124.0, FIELD_Y - 1.0], 116.0)
    }

    fn refresh_box() -> ([f32; 2], f32) {
        ([WIDTH - 124.0, TAB_Y], 116.0)
    }

    fn tab_box(index: usize) -> ([f32; 2], f32) {
        ([8.0 + index as f32 * 86.0, TAB_Y], 82.0)
    }

    fn row_box(visible: usize) -> ([f32; 2], [f32; 2]) {
        ([8.0, LIST_Y + visible as f32 * ROW_H], [WIDTH - 40.0, ROW_H])
    }

    pub fn hit(&self, cursor: [f32; 2]) -> Option<Hit> {
        let local = self.frame.local(cursor, HEIGHT)?;
        if let Some(hit) = self.frame.title_hit(local) {
            return Some(Hit::Title(hit));
        }
        if self.frame.minimized {
            return Some(Hit::Window);
        }
        for index in 0..TABS.len() {
            let (corner, width) = Self::tab_box(index);
            if contains(corner, [width, TAB_H], local) {
                return Some(Hit::Tab(index));
            }
        }
        let (corner, width) = Self::refresh_box();
        if contains(corner, [width, TAB_H], local) {
            return Some(Hit::Refresh);
        }
        for (field, _, corner, width) in self.fields() {
            if contains(corner, [width, FIELD_H], local) {
                return Some(Hit::Field(field));
            }
        }
        if self.primary_label().is_some() {
            let (corner, width) = Self::primary_box();
            if contains(corner, [width, 20.0], local) {
                return Some(Hit::Primary);
            }
        }
        if self.secondary_label().is_some() {
            let (corner, width) = Self::secondary_box();
            if contains(corner, [width, 20.0], local) {
                return Some(Hit::Secondary);
            }
        }
        // Scroll arrows at the list's right edge.
        if contains([WIDTH - 28.0, LIST_Y], [20.0, 20.0], local) {
            return Some(Hit::ScrollUp);
        }
        if contains([WIDTH - 28.0, LIST_Y + (VISIBLE as f32) * ROW_H - 20.0], [20.0, 20.0], local) {
            return Some(Hit::ScrollDown);
        }
        for visible in 0..VISIBLE {
            let (corner, size) = Self::row_box(visible);
            if contains(corner, size, local) {
                return Some(Hit::Row(visible));
            }
        }
        Some(Hit::Window)
    }

    fn number(&self, field: Field) -> Option<u64> {
        self.field_text(field).trim().parse().ok().filter(|&value| value > 0)
    }

    fn selected_row(&self) -> Option<&Row> {
        self.selected.and_then(|index| self.rows.get(index))
    }

    /// The primary button's intent, or a local status refusal. Local
    /// checks are UX only; the server re-validates everything.
    fn primary_intent(&mut self) -> Option<String> {
        match self.tab {
            Tab::Browse => match (self.selected_row(), self.number(Field::Qty)) {
                (Some(row), Some(qty)) if row.kind == "listing" => Some(format!("buy\t{}\t{qty}", row.id)),
                (None, _) => {
                    self.status = "Select a listing first.".to_owned();
                    None
                }
                _ => {
                    self.status = "Enter a quantity.".to_owned();
                    None
                }
            },
            Tab::Sell => match (self.selected_row(), self.number(Field::Qty), self.number(Field::Price)) {
                (Some(row), Some(qty), Some(price)) if row.kind == "inv" => Some(format!("list\t{}\t{qty}\t{price}", row.id)),
                (None, _, _) => {
                    self.status = "Select an inventory item first.".to_owned();
                    None
                }
                _ => {
                    self.status = "Enter quantity and price.".to_owned();
                    None
                }
            },
            Tab::Orders => match self.selected_row() {
                // A selected stranger's order sells into it; otherwise the
                // fields create a new buy order.
                Some(row) if row.kind == "order" => match self.number(Field::Qty) {
                    Some(qty) => Some(format!("order_sell\t{}\t{qty}", row.id)),
                    None => {
                        self.status = "Enter a quantity to sell.".to_owned();
                        None
                    }
                },
                _ => match (self.number(Field::Item), self.number(Field::Qty), self.number(Field::Price)) {
                    (Some(item), Some(qty), Some(price)) => Some(format!("order_create\t{item}\t{qty}\t{price}")),
                    _ => {
                        self.status = "Select a buy order to sell into, or fill item ID, qty and price to create one.".to_owned();
                        None
                    }
                },
            },
            Tab::Mine => match self.selected_row() {
                Some(row) if row.kind == "mine" => Some(format!("cancel\t{}", row.id)),
                _ => {
                    self.status = "Select one of your listings first.".to_owned();
                    None
                }
            },
            Tab::Claims => match self.selected_row() {
                Some(row) => Some(format!("claim\t{}", row.id)),
                None => {
                    self.status = "Select a claim, or Claim all.".to_owned();
                    None
                }
            },
            Tab::History => None,
        }
    }

    fn secondary_intent(&mut self) -> Option<String> {
        match self.tab {
            Tab::Browse => Some(Tab::Browse.load_intent(&self.search)),
            Tab::Orders => match self.selected_row() {
                Some(row) if row.kind == "myorder" => Some(format!("order_cancel\t{}", row.id)),
                _ => {
                    self.status = "Select one of your buy orders (marked Yours) first.".to_owned();
                    None
                }
            },
            Tab::Claims => Some("claim_all".to_owned()),
            _ => None,
        }
    }

    /// A click: returns the intent to send, if any. Title close/minimize
    /// and selection/scroll stay local.
    pub fn click(&mut self, hit: Hit) -> Option<String> {
        match hit {
            Hit::Title(title) => {
                self.frame.click_title(title);
                if !self.frame.open {
                    self.focus = None;
                }
                None
            }
            Hit::Tab(index) => {
                let tab = [Tab::Browse, Tab::Sell, Tab::Orders, Tab::Mine, Tab::Claims, Tab::History][index.min(5)];
                self.tab = tab;
                self.focus = None;
                Some(tab.load_intent(&self.search))
            }
            Hit::Field(field) => {
                self.focus = Some(field);
                None
            }
            Hit::Row(visible) => {
                let index = self.scroll + visible;
                if index < self.rows.len() {
                    self.selected = Some(index);
                    // Prefill quantity with the row's amount on Sell, and
                    // the item ID on Orders, as a starting point.
                    let row = &self.rows[index];
                    if self.tab == Tab::Sell {
                        self.qty = row.amount.to_string();
                    }
                    if self.tab == Tab::Orders {
                        self.item = row.item_id.to_string();
                    }
                }
                self.focus = None;
                None
            }
            Hit::Primary => self.primary_intent(),
            Hit::Secondary => self.secondary_intent(),
            Hit::Refresh => Some(self.tab.load_intent(&self.search)),
            Hit::ScrollUp => {
                self.scroll = self.scroll.saturating_sub(VISIBLE);
                None
            }
            Hit::ScrollDown => {
                if self.scroll + VISIBLE < self.rows.len() {
                    self.scroll += VISIBLE;
                }
                None
            }
            Hit::Window => {
                self.focus = None;
                None
            }
        }
    }

    pub fn wheel(&mut self, lines: i32) {
        if lines > 0 {
            self.scroll = self.scroll.saturating_sub(lines as usize);
        } else if lines < 0 {
            let max = self.rows.len().saturating_sub(VISIBLE);
            self.scroll = (self.scroll + (-lines) as usize).min(max);
        }
    }

    pub fn type_text(&mut self, text: &str) {
        let Some(field) = self.focus else { return };
        let (target, cap, digits) = match field {
            Field::Search => (&mut self.search, 48, false),
            Field::Item => (&mut self.item, 10, true),
            Field::Qty => (&mut self.qty, 10, true),
            Field::Price => (&mut self.price, 12, true),
        };
        for character in text.chars().filter(|c| !c.is_control() && *c != '\t') {
            if digits && !character.is_ascii_digit() {
                continue;
            }
            if target.chars().count() < cap {
                target.push(character);
            }
        }
    }

    pub fn backspace(&mut self) {
        let Some(field) = self.focus else { return };
        match field {
            Field::Search => self.search.pop(),
            Field::Item => self.item.pop(),
            Field::Qty => self.qty.pop(),
            Field::Price => self.price.pop(),
        };
    }

    /// Enter in a field: search on Browse's search box, else the primary action.
    pub fn enter(&mut self) -> Option<String> {
        if self.focus == Some(Field::Search) {
            return Some(Tab::Browse.load_intent(&self.search));
        }
        self.primary_intent()
    }

    /// Tabs, buttons and fields on screen, for the test driver.
    pub fn button_boxes(&self) -> Vec<(String, [f32; 4])> {
        if !self.frame.open || self.frame.minimized {
            return Vec::new();
        }
        let place = |corner: [f32; 2], size: [f32; 2]| {
            let [x, y] = self.frame.at(corner);
            [x, y, size[0], size[1]]
        };
        let mut boxes: Vec<(String, [f32; 4])> = TABS
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let (corner, width) = Self::tab_box(index);
                (format!("ah_tab_{}", name.to_lowercase().replace(' ', "_")), place(corner, [width, TAB_H]))
            })
            .collect();
        let (corner, width) = Self::refresh_box();
        boxes.push(("ah_refresh".to_owned(), place(corner, [width, TAB_H])));
        if self.primary_label().is_some() {
            let (corner, width) = Self::primary_box();
            boxes.push(("ah_primary".to_owned(), place(corner, [width, 20.0])));
        }
        if self.secondary_label().is_some() {
            let (corner, width) = Self::secondary_box();
            boxes.push(("ah_secondary".to_owned(), place(corner, [width, 20.0])));
        }
        for (field, _, corner, width) in self.fields() {
            boxes.push((format!("ah_field_{field:?}").to_lowercase(), place(corner, [width, FIELD_H])));
        }
        boxes
    }

    fn truncate(font: &Font, text: &str, width: f32) -> String {
        if font.width(text) <= width {
            return text.to_owned();
        }
        let mut cut = String::new();
        for character in text.chars() {
            if font.width(&format!("{cut}{character}...")) > width {
                break;
            }
            cut.push(character);
        }
        format!("{cut}...")
    }

    pub fn draw<'a>(&self, layer: &mut Layer<'a>, chrome: &'a Chrome, font: &Font, pointer: [f32; 2]) {
        let at = |local: [f32; 2]| self.frame.at(local);
        self.frame.draw_title(layer, chrome, "Auction House", pointer);
        if self.frame.minimized {
            return;
        }
        // One 40% layer over the whole body (chrome.white), then the
        // opaque footer strip over its bottom: no zone at another opacity
        // and no see-through strip under the status line.
        chrome.draw_body(layer, self.frame.position, [WIDTH, HEIGHT]);
        for (index, name) in TABS.iter().enumerate() {
            let (corner, width) = Self::tab_box(index);
            let look = if index == self.tab.index() {
                2
            } else if contains(at(corner), [width, TAB_H], pointer) {
                1
            } else {
                0
            };
            chrome.draw_text_button(layer, font, at(corner), width, name, look);
        }
        let (corner, width) = Self::refresh_box();
        let look = usize::from(contains(at(corner), [width, TAB_H], pointer));
        chrome.draw_text_button(layer, font, at(corner), width, "Refresh", look);

        for (field, label, corner, width) in self.fields() {
            layer.texts.push((label.to_owned(), at([corner[0], corner[1] - 14.0]), MUTED));
            layer.sprites.push((&chrome.selection, at(corner), [width, FIELD_H]));
            let text = self.field_text(field);
            let shown = if self.focus == Some(field) { format!("{text}|") } else { text.to_owned() };
            layer.texts.push((Self::truncate(font, &shown, width - 6.0), at([corner[0] + 3.0, corner[1] + 2.0]), TEXT));
        }
        if let Some(label) = self.primary_label() {
            let (corner, width) = Self::primary_box();
            let look = usize::from(contains(at(corner), [width, 20.0], pointer));
            chrome.draw_text_button(layer, font, at(corner), width, label, look);
        }
        if let Some(label) = self.secondary_label() {
            let (corner, width) = Self::secondary_box();
            let look = usize::from(contains(at(corner), [width, 20.0], pointer));
            chrome.draw_text_button(layer, font, at(corner), width, label, look);
        }

        // Column headers.
        let headers: [(&str, f32); 4] = [("Item", 8.0), ("Qty", 330.0), ("Price each", 400.0), ("Seller / note", 500.0)];
        for (label, x) in headers {
            layer.texts.push((label.to_owned(), at([x, LIST_Y - 16.0]), MUTED));
        }
        if self.rows.is_empty() {
            layer.texts.push(("Nothing here yet.".to_owned(), at([8.0, LIST_Y + 2.0]), MUTED));
        }
        for visible in 0..VISIBLE {
            let index = self.scroll + visible;
            let Some(row) = self.rows.get(index) else { break };
            let (corner, size) = Self::row_box(visible);
            if self.selected == Some(index) {
                layer.sprites.push((&chrome.selection, at(corner), size));
            }
            let y = corner[1] + 2.0;
            let name = match row.kind.as_str() {
                "myorder" => format!("{} (Yours)", row.label()),
                "hist_buy" => format!("Bought {}", row.label()),
                "hist_sell" => format!("Sold {}", row.label()),
                _ => row.label(),
            };
            layer.texts.push((Self::truncate(font, &name, 314.0), at([8.0, y]), TEXT));
            layer.texts.push((group(row.amount), at([330.0, y]), TEXT));
            if row.price > 0 {
                layer.texts.push((format!("{}z", group(row.price)), at([400.0, y]), TEXT));
            }
            layer.texts.push((Self::truncate(font, &row.extra, 100.0), at([500.0, y]), MUTED));
        }
        // Scroll arrows (text buttons, narrow).
        chrome.draw_text_button(layer, font, at([WIDTH - 28.0, LIST_Y]), 20.0, "^", 0);
        chrome.draw_text_button(layer, font, at([WIDTH - 28.0, LIST_Y + VISIBLE as f32 * ROW_H - 20.0]), 20.0, "v", 0);

        // Opaque footer with the status line and row count.
        let [_, footer_y, _, _] = Self::footer_box();
        chrome.draw_footer(layer, at([0.0, HEIGHT]), WIDTH, FOOTER);
        layer.texts.push((Self::truncate(font, &self.status, WIDTH - 110.0), at([8.0, footer_y + 7.0]), TEXT));
        let count = format!("{} rows", self.rows.len());
        layer.texts.push((count.clone(), at([WIDTH - 8.0 - font.width(&count), footer_y + 7.0]), MUTED));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window_with(lines: &[&str]) -> Window {
        let mut window = Window::default();
        for line in lines {
            window.apply_line(line);
        }
        window
    }

    #[test]
    fn begin_row_end_fill_the_window() {
        let window = window_with(&[
            "BEGIN\tbrowse\tCheapest first.",
            "ROW\tlisting\t7\t909\tJellopy\t10\t500\tSeller\t0",
            "ROW\tlisting\t8\t4001\tPoring Card\t1\t900000\tOther\t0",
            "END",
        ]);
        assert!(window.frame.open);
        assert_eq!(window.tab, Tab::Browse);
        assert_eq!(window.rows.len(), 2);
        assert_eq!(window.rows[0].name, "Jellopy");
        assert_eq!(window.status, "Cheapest first.");
    }

    #[test]
    fn buy_intent_uses_selected_listing_and_qty() {
        let mut window = window_with(&["BEGIN\tbrowse\tok", "ROW\tlisting\t7\t909\tJellopy\t10\t500\tSeller\t0", "END"]);
        window.click(Hit::Row(0));
        window.qty = "3".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("buy\t7\t3"));
    }

    #[test]
    fn sell_and_order_intents() {
        let mut window = window_with(&["BEGIN\tsell\tok", "ROW\tinv\t5\t909\tJellopy\t10\t0\t\t0", "END"]);
        window.click(Hit::Row(0));
        assert_eq!(window.qty, "10");
        window.price = "250".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("list\t5\t10\t250"));

        let mut window = window_with(&["BEGIN\torders\tok", "ROW\torder\t9\t909\tJellopy\t4\t300\tBuyer\t0", "END"]);
        window.click(Hit::Row(0));
        window.qty = "2".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("order_sell\t9\t2"));

        let mut window = window_with(&["BEGIN\torders\tok", "END"]);
        window.item = "909".to_owned();
        window.qty = "4".to_owned();
        window.price = "300".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("order_create\t909\t4\t300"));
    }

    #[test]
    fn cancel_and_claim_intents() {
        let mut window = window_with(&["BEGIN\tmine\tok", "ROW\tmine\t3\t909\tJellopy\t2\t100\t\t0", "END"]);
        window.click(Hit::Row(0));
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("cancel\t3"));

        let mut window = window_with(&["BEGIN\tclaims\tok", "ROW\tclaim_zeny\t4\t0\tSale: Jellopy x1\t1\t475\t\t0", "END"]);
        window.click(Hit::Row(0));
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("claim\t4"));
        assert_eq!(window.click(Hit::Secondary).as_deref(), Some("claim_all"));

        let mut window = window_with(&["BEGIN\torders\tok", "ROW\tmyorder\t6\t909\tJellopy\t4\t300\tMe\t0", "END"]);
        window.click(Hit::Row(0));
        assert_eq!(window.click(Hit::Secondary).as_deref(), Some("order_cancel\t6"));
    }

    #[test]
    fn footer_covers_the_whole_bottom() {
        // Friheim footer rule: the opaque strip spans the full width and
        // reaches the window's bottom edge, over the 40% body.
        assert_eq!(Window::footer_box(), [0.0, HEIGHT - FOOTER, WIDTH, FOOTER]);
        assert!(LIST_Y + VISIBLE as f32 * ROW_H <= HEIGHT - FOOTER);
    }

    #[test]
    fn typing_filters_and_caps() {
        let mut window = Window { focus: Some(Field::Qty), ..Window::default() };
        window.qty.clear();
        window.type_text("12a3");
        assert_eq!(window.qty, "123");
        window.focus = Some(Field::Search);
        window.type_text(&"x".repeat(60));
        assert_eq!(window.search.chars().count(), 48);
    }
}
