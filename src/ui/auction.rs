//! The Friheim Auction House full-screen window: a left rail with the
//! sections (Browse, Sell / Publish, Buy Orders, My Listings, Claims,
//! History), categories and filters, and a right work area with search,
//! the results table and a detail / publish panel. WoW in structure,
//! Ragnarok/Friheim in skin: the client's translucent panels, navy/teal/
//! gold text accents, no borrowed assets or layout.
//!
//! Protocol (private packets CZ 0x0F01 / ZC 0x0F02): the window only
//! sends tab-separated intents; the server re-validates items, payment,
//! escrow, fees and limits and answers with BEGIN/ROW/END data lines.
//! Nothing Auction House reaches the chat window. The server is
//! authoritative: a row here is a snapshot, never a promise, and every
//! action's reply is a fresh snapshot with a status line.
//!
//! Multiple currencies (see `docs/auction-house-currencies.md` in
//! friheim-market-ui, mirroring the deployed server script
//! `npc/custom/friheim/auction_house.txt` `OnAhWindow` and its
//! `friheim_ah_currency` catalogue): a listing/order/claim is priced in
//! ONE currency — zeny, an episode coin/token or other valuable as an
//! item currency (`blacksmith_blessing`, `mora_coin`, …), any stackable
//! item as `barter_<item id>`, earned credits from gameplay only, or
//! cosmetic credits (separate balance, costume items only). Currencies
//! are never converted into each other here: there is no exchange rate,
//! no combined total, and price sorting groups by currency before
//! comparing amounts within that currency. Opening the currency picker
//! sends the `currencies` intent; its snapshot (catalogue rows plus a
//! balance row per currency) is the server's word on what is enabled,
//! the tax and the max price. Until it arrives only zeny can be sent
//! (the v1 intents, byte for byte) and every other currency is shown
//! but refused locally with an honest status instead of silently
//! falling back to zeny.
//!
//! Full-screen backend contract (optional, capability-gated): a server
//! that speaks it pushes `BEGIN capabilities` with `ROW capability
//! <code>` lines (`categories`, `search`, `detail`, `preview`) after a
//! tab snapshot. Only then does the client send the extra intents —
//! `browse\t<search>\t<category>\t<currency|all>\t<sort>` for server
//! search, `detail\t<row id>` on selection, and `buy_preview` /
//! `publish_preview` / `order_preview` (same tail as the action) before
//! the confirming action. Answers: `BEGIN categories` + `ROW category
//! <code> <label> <count>`, `BEGIN detail`/`BEGIN preview` + `ROW
//! detail <text...>` lines, `BEGIN error\t<message>` for a structured
//! refusal. Row lines may append `category subcategory expires` after
//! the currency tail. Without capabilities everything degrades to the
//! v1 intents above, categories filter the snapshot locally, and the
//! detail panel shows a local estimate the server still re-validates.

use rustnarok_client::text::Font;

use crate::shop::group;
use crate::window::{Chrome, Frame, TITLE_HEIGHT, TitleHit};
use crate::{Layer, contains, screen};

/// Full-screen geometry: the window fills the canvas with a small
/// margin (1000x744 on the classic 1024x768), capped so ultrawide
/// canvases keep a readable measure. Computed from the live canvas so
/// a resize is picked up on the next frame (`sync_frame`).
pub fn width() -> f32 {
    (screen()[0] - 24.0).clamp(880.0, 1240.0)
}

pub fn height() -> f32 {
    (screen()[1] - 24.0).clamp(620.0, 920.0)
}

/// The opaque footer strip (status line) along the bottom.
const FOOTER: f32 = 29.0;
const TABS: [&str; 6] = ["Browse", "Sell / Publish", "Buy Orders", "My Listings", "Claims", "History"];
const TAB_VERBS: [&str; 6] = ["browse", "sell", "orders", "mine", "claims", "history"];
/// Left rail: sections, categories, filters, balances.
const RAIL_X: f32 = 8.0;
const RAIL_W: f32 = 216.0;
const SECTION_Y: f32 = TITLE_HEIGHT + 10.0;
const SECTION_H: f32 = 24.0;
const CATEGORY_LABEL_Y: f32 = SECTION_Y + 6.0 * (SECTION_H + 2.0) + 10.0;
const CATEGORY_Y: f32 = CATEGORY_LABEL_Y + 16.0;
const CATEGORY_H: f32 = 19.0;
/// Right work area: search row, filter chips, table, detail panel.
const RIGHT_X: f32 = RAIL_X + RAIL_W + 8.0;
const SEARCH_Y: f32 = TITLE_HEIGHT + 24.0;
const SEARCH_H: f32 = 20.0;
const CHIPS_Y: f32 = SEARCH_Y + SEARCH_H + 6.0;
const TABLE_HEAD_Y: f32 = CHIPS_Y + 24.0;
const LIST_Y: f32 = TABLE_HEAD_Y + 16.0;
const ROW_H: f32 = 20.0;
const DETAIL_H: f32 = 164.0;
const FIELD_H: f32 = 18.0;
const CONTROL_H: f32 = 20.0;
const TEXT: [u8; 3] = [0, 0, 0];
const MUTED: [u8; 3] = [0x55, 0x55, 0x55];
const NAVY: [u8; 3] = [0x1B, 0x3A, 0x5C];
const TEAL: [u8; 3] = [0x00, 0x6E, 0x7A];
const GOLD: [u8; 3] = [0x7A, 0x5C, 0x00];
const ERROR: [u8; 3] = [0xA0, 0x1A, 0x1A];
/// The currency picker overlay: an opaque box over the table.
const PICKER_VISIBLE: usize = 12;

fn right_w() -> f32 {
    width() - RIGHT_X - 8.0
}

fn detail_y() -> f32 {
    height() - FOOTER - DETAIL_H - 8.0
}

/// Rows that fit between the table head and the detail panel.
fn visible_rows() -> usize {
    (((detail_y() - 8.0 - LIST_Y) / ROW_H).floor() as usize).max(4)
}

fn picker_box() -> [f32; 4] {
    [RIGHT_X, CHIPS_Y, 470.0_f32.min(right_w()), 20.0 + PICKER_VISIBLE as f32 * ROW_H + 8.0]
}

/// Built-in categories, used until the server sends its own metadata.
/// Local grouping is by the row's server category when present, else
/// by item-name keywords — a snapshot filter, never a server promise.
const CATEGORIES: [(&str, &str); 9] = [
    ("all", "All Items"),
    ("weapons", "Weapons"),
    ("armor", "Armor"),
    ("cards", "Cards"),
    ("consumables", "Consumables"),
    ("ammunition", "Ammunition"),
    ("materials", "Materials / Etc."),
    ("costumes", "Costumes"),
    ("other", "Other"),
];

fn classify(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if lower.ends_with(" card") || has(&[" card [", "card of "]) {
        "cards"
    } else if has(&["costume", "shadow "]) {
        "costumes"
    } else if has(&["arrow", "bullet", "cannon ball", "kunai", "shuriken"]) {
        "ammunition"
    } else if has(&[
        "sword", "dagger", "knife", "axe", "mace", "bow", "staff", "rod", "spear", "katar", "knuckle", "whip", "guitar", "lute", "book", "rifle", "shotgun",
        "revolver", "gatling", "grenade", "huuma", "claw", "blade", "hammer", "wand", "crossbow", "javelin", "trident", "halberd",
    ]) {
        "weapons"
    } else if has(&[
        "armor",
        "robe",
        "coat",
        "shield",
        "guard",
        "boots",
        "shoes",
        "sandals",
        "manteau",
        "muffler",
        "hood",
        "hat",
        "cap",
        "helm",
        "circlet",
        "crown",
        "ribbon",
        "earring",
        "ring",
        "necklace",
        "glove",
        "garment",
        "suit",
        "plate",
        "mail",
        "buckler",
        "mantle",
        "shoulder",
        "greaves",
        "mask",
        "glasses",
        "sunglasses",
        "brooch",
        "belt",
        "scarf",
    ]) {
        "armor"
    } else if has(&["potion", "elixir", "scroll", "wing", "berry", "juice", "milk", "food", "dish", "bottle", "bomb", "trap", "gemstone"]) {
        "consumables"
    } else if has(&[
        "ore", "gem", "stone", "crystal", "scale", "feather", "skin", "shell", "horn", "tooth", "bone", "herb", "powder", "fragment", "shard", "essence",
        "dust", "thread", "cloth", "leather", "iron", "steel", "gold", "silver", "copper", "jellopy", "fluff", "cotton", "stem",
    ]) {
        "materials"
    } else {
        "other"
    }
}

/// What the work area is doing: a snapshot on its way, ready, or a
/// structured server refusal the player can retry from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Loading,
    Ready,
    Error(String),
}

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

/// One currency the window can price in, mirroring a row of the server
/// catalogue (`friheim_ah_currency`) plus the client-side `barter`
/// pseudo-entry. The built-in entries below are the display fallback;
/// the server's `currencies` snapshot overrides label, kind, backing
/// item, enabled, tax, max price and balance, and can add currencies
/// (a new episode token is a new catalogue row, no client patch).
/// `enabled` means the server advertised it as accepted; only zeny
/// starts enabled, so nothing non-zeny is sent before the snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Currency {
    /// Catalogue code (`zeny`, `mora_coin`, `earned_credit`, …), at
    /// most 32 characters; `barter` for the pseudo-entry.
    pub code: String,
    pub label: String,
    /// zeny | item | earned_credit | cosmetic_credit | barter
    pub kind: String,
    /// Backing item for item currencies (episode coins, Blacksmith
    /// Blessing, …); 0 for zeny/credits and for generic barter (the
    /// seller names the item, sent as `barter_<item id>`).
    pub item_id: u32,
    /// The player's balance as last sent by the server; `None` =
    /// unknown, shown as "—", never guessed.
    pub balance: Option<u64>,
    pub enabled: bool,
    /// Sale tax in this currency, in percent (seller-paid sink).
    pub tax_percent: u32,
    /// Highest price per unit the server accepts in this currency.
    pub max_price: u64,
}

impl Currency {
    fn builtin(code: &str, label: &str, kind: &str, item_id: u32, tax_percent: u32, max_price: u64) -> Self {
        Self { code: code.to_owned(), label: label.to_owned(), kind: kind.to_owned(), item_id, balance: None, enabled: code == "zeny", tax_percent, max_price }
    }

    fn kind_label(&self) -> &'static str {
        match self.kind.as_str() {
            "zeny" => "Currency",
            "item" => "Item currency",
            "barter" => "Barter item",
            "earned_credit" => "Earned credits",
            "cosmetic_credit" => "Cosmetic credits",
            _ => "Currency",
        }
    }

    /// Picker line: kind, name, backing item, balance, tax and honest
    /// availability.
    fn picker_label(&self) -> String {
        let mut label = format!("[{}] {}", self.kind_label(), self.label);
        if self.item_id > 0 {
            label.push_str(&format!(" (item {})", self.item_id));
        }
        if let Some(balance) = self.balance {
            label.push_str(&format!(" — you have {}", group(balance)));
        }
        label.push_str(&format!(" — tax {}%", self.tax_percent));
        if !self.enabled {
            label.push_str(" — not enabled yet");
        }
        label
    }
}

/// The built-in catalogue, in the server's seeded sort order; item IDs,
/// tax and caps from `friheim_ah_currency`'s seed rows. The server's
/// `currencies` snapshot overrides all of it, so this list can grow
/// server-side without a client patch. `barter` is last: it has no
/// catalogue row, the seller/buyer names the item and the code sent is
/// `barter_<item id>` (server-validated stackable item, 5% tax, max
/// price 100,000).
pub fn builtin_currencies() -> Vec<Currency> {
    [
        ("zeny", "Zeny", "zeny", 0, 5, 500_000_000),
        ("blacksmith_blessing", "Blacksmith Blessing", "item", 6635, 5, 10_000),
        ("mora_coin", "Mora Coin", "item", 6380, 5, 100_000),
        ("manuk_coin", "Manuk Coin", "item", 6080, 5, 100_000),
        ("splendide_coin", "Splendide Coin", "item", 6081, 5, 100_000),
        ("eden_merit_badge", "Eden Merit Badge", "item", 6495, 5, 100_000),
        ("kvm_badge", "KVM Badge", "item", 6376, 5, 100_000),
        ("war_badge", "War Badge", "item", 7773, 5, 100_000),
        ("geffen_magic_coin", "Geffen Magic Coin", "item", 6671, 5, 100_000),
        ("gray_shard", "Gray Shard", "item", 6672, 5, 100_000),
        ("temporal_crystal", "Temporal Crystal", "item", 6607, 5, 100_000),
        ("bloody_coin", "Bloody Coin", "item", 7642, 5, 100_000),
        // Earned credits come from playing (never bought, no
        // pay-to-win); cosmetic credits are a separate balance and
        // only ever price costume items, at 0% tax. The server
        // enforces both; they never convert into each other or zeny.
        ("earned_credit", "Earned Credits", "earned_credit", 0, 5, 1_000_000),
        ("cosmetic_credit", "Cosmetic Credits", "cosmetic_credit", 0, 0, 1_000_000),
        ("barter", "Barter (name an item)", "barter", 0, 5, 100_000),
    ]
    .into_iter()
    .map(|(code, label, kind, item_id, tax_percent, max_price)| Currency::builtin(code, label, kind, item_id, tax_percent, max_price))
    .collect()
}

/// One server row: `ROW kind id item_id name amount price extra
/// refine` plus the appended `currency_code currency_item_id` tail
/// (absent = zeny, old rows). `price` is per unit of the listed item,
/// in `currency_code` units; for claims it is the total proceeds in
/// that currency. Catalogue/balance rows of the `currencies` answer
/// are handled in `apply_line`, never listed here.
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
    pub currency_code: String,
    pub currency_item_id: u32,
    /// Server category code (full-screen tail, absent on v1 rows).
    pub category: String,
    pub subcategory: String,
    /// Expiry / time-left text as the server sent it ("" = unknown).
    pub expires: String,
}

impl Row {
    fn parse(fields: &[&str]) -> Option<Self> {
        if fields.len() < 9 || fields[0] != "ROW" || matches!(fields[1], "currency" | "balance" | "category" | "capability" | "detail") {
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
            currency_code: fields.get(9).filter(|code| !code.is_empty()).map_or_else(|| "zeny".to_owned(), |code| (*code).to_owned()),
            currency_item_id: fields.get(10).and_then(|item| item.parse().ok()).unwrap_or(0),
            category: fields.get(11).map_or_else(String::new, |code| (*code).to_owned()),
            subcategory: fields.get(12).map_or_else(String::new, |code| (*code).to_owned()),
            expires: fields.get(13).map_or_else(String::new, |text| (*text).to_owned()),
        })
    }

    /// The category this row filters under: the server's code when it
    /// sent one, else the local name grouping.
    fn category_code(&self) -> &str {
        if self.category.is_empty() { classify(&self.name) } else { &self.category }
    }

    fn label(&self) -> String {
        if self.refine > 0 { format!("+{} {}", self.refine, self.name) } else { self.name.clone() }
    }

    /// "500z", "3 x Mora Coin", "2 x Blacksmith Blessing", "10 x
    /// Earned Credits", "2 x item 12103" (barter). The currency is
    /// always named — a bare number would imply zeny and invite a
    /// conversion that does not exist. An unknown code still renders
    /// honestly under its own code.
    fn price_label(&self, currencies: &[Currency]) -> String {
        if self.price == 0 {
            return String::new();
        }
        if self.currency_code == "zeny" {
            return format!("{}z", group(self.price));
        }
        let name = match self.currency_code.as_str() {
            "earned_credit" => "Earned Credits".to_owned(),
            "cosmetic_credit" => "Cosmetic Credits".to_owned(),
            code if code.starts_with("barter_") => format!("item {}", self.currency_item_id),
            code => currencies.iter().find(|currency| currency.code == code).map_or_else(|| code.to_owned(), |currency| currency.label.clone()),
        };
        format!("{} x {}", group(self.price), name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Search,
    Item,
    Qty,
    Price,
    PayItem,
    MinPrice,
    MaxPrice,
    RefineMin,
}

/// Which list the currency picker is choosing for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickerFor {
    /// The currency a new listing / buy order is priced in (Sell, Orders).
    Pay,
    /// The Browse/Mine/Claims/History row filter.
    Filter,
}

/// Row filter: everything, one currency kind, or one currency.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Filter {
    All,
    Category(String),
    Currency(String),
}

/// Currency kinds in picker order, with their filter labels.
const KINDS: [(&str, &str); 5] =
    [("zeny", "Zeny"), ("item", "Item currencies"), ("barter", "Barter items"), ("earned_credit", "Earned credits"), ("cosmetic_credit", "Cosmetic credits")];

impl Filter {
    fn label(&self, currencies: &[Currency]) -> String {
        match self {
            Filter::All => "All currencies".to_owned(),
            Filter::Category(kind) => KINDS.iter().find(|(name, _)| name == kind).map_or_else(|| kind.clone(), |(_, label)| (*label).to_owned()),
            Filter::Currency(code) => currencies.iter().find(|currency| &currency.code == code).map_or_else(|| code.clone(), |currency| currency.label.clone()),
        }
    }

    fn accepts(&self, row: &Row, currencies: &[Currency]) -> bool {
        match self {
            Filter::All => true,
            Filter::Currency(code) => &row.currency_code == code,
            Filter::Category(kind) if kind == "barter" => row.currency_code.starts_with("barter_"),
            Filter::Category(kind) => currencies.iter().find(|currency| currency.code == row.currency_code).is_some_and(|currency| &currency.kind == kind),
        }
    }
}

/// Honest sorts only: price compares amounts inside one currency,
/// grouped by currency — never across currencies, because no exchange
/// rate exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Server,
    PriceLow,
    PriceHigh,
    Name,
    Quantity,
}

impl Sort {
    fn next(self) -> Self {
        match self {
            Sort::Server => Sort::PriceLow,
            Sort::PriceLow => Sort::PriceHigh,
            Sort::PriceHigh => Sort::Name,
            Sort::Name => Sort::Quantity,
            Sort::Quantity => Sort::Server,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Sort::Server => "Sort: server order",
            Sort::PriceLow => "Sort: price low-high (per currency)",
            Sort::PriceHigh => "Sort: price high-low (per currency)",
            Sort::Name => "Sort: name",
            Sort::Quantity => "Sort: quantity",
        }
    }

    fn code(self) -> &'static str {
        match self {
            Sort::Server => "server",
            Sort::PriceLow => "price_low",
            Sort::PriceHigh => "price_high",
            Sort::Name => "name",
            Sort::Quantity => "quantity",
        }
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Hit {
    Title(TitleHit),
    Tab(usize),
    Category(usize),
    ClearFilters,
    ClearCategory,
    ClearCurrency,
    Field(Field),
    Row(usize),
    Primary,
    Secondary,
    Refresh,
    CurrencyPicker,
    FilterPicker,
    SortCycle,
    PickerRow(usize),
    PickerUp,
    PickerDown,
    ScrollUp,
    ScrollDown,
    Window,
}

/// One currency-picker row and what choosing it does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum PickerEntry {
    Pay(String),
    All,
    Category(String),
    Currency(String),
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
    /// Barter only: the item ID the seller/buyer asks to be paid in.
    pub pay_item: String,
    /// The extensible currency catalogue (built-ins, overridden by
    /// the server's `currencies` snapshot).
    pub currencies: Vec<Currency>,
    /// Currency chosen for a new listing / buy order (a catalogue
    /// code, or `barter` for the name-an-item pseudo-entry).
    pub pay_currency: String,
    /// The server answered a `currencies` snapshot, so non-zeny
    /// currencies it enabled (and barter) may be sent.
    pub currencies_loaded: bool,
    filter: Filter,
    sort: Sort,
    picker: Option<PickerFor>,
    picker_scroll: usize,
    /// Selected category code ("all" = no category filter).
    pub category: String,
    /// Categories the server sent (`BEGIN categories`); empty = the
    /// built-in list with local grouping.
    pub server_categories: Vec<(String, String)>,
    /// Full-screen capabilities the server advertised; extra intents
    /// are only sent for codes in here (fallback = v1 intents).
    pub capabilities: Vec<String>,
    pub phase: Phase,
    /// Server detail lines for the selected row (capability `detail`).
    pub detail_lines: Vec<String>,
    /// Server preview lines awaiting the confirming click.
    pub preview_lines: Vec<String>,
    pending_intent: Option<String>,
    /// Claims seen in the last Claims snapshot (rail badge).
    pub claims_badge: usize,
    pub min_price: String,
    pub max_price: String,
    pub refine_min: String,
    /// A `BEGIN categories`/`capabilities`/`detail`/`preview` block is
    /// being read; its ROW lines are metadata, not table rows.
    reading: Option<&'static str>,
}

impl Default for Window {
    fn default() -> Self {
        let [screen_w, screen_h] = screen();
        Self {
            frame: Frame::new([((screen_w - width()) / 2.0).max(0.0).floor(), ((screen_h - height()) / 2.0).max(0.0).floor()], width()),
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
            pay_item: String::new(),
            currencies: builtin_currencies(),
            pay_currency: "zeny".to_owned(),
            currencies_loaded: false,
            filter: Filter::All,
            sort: Sort::Server,
            picker: None,
            picker_scroll: 0,
            category: "all".to_owned(),
            server_categories: Vec::new(),
            capabilities: Vec::new(),
            phase: Phase::Loading,
            detail_lines: Vec::new(),
            preview_lines: Vec::new(),
            pending_intent: None,
            claims_badge: 0,
            min_price: String::new(),
            max_price: String::new(),
            refine_min: String::new(),
            reading: None,
        }
    }
}

impl Window {
    /// The footer strip's box inside the window: opaque, full width, and
    /// the last thing drawn over the translucent body (no see-through
    /// strip under the status line — the Friheim footer rule).
    pub fn footer_box() -> [f32; 4] {
        [0.0, height() - FOOTER, width(), FOOTER]
    }

    /// The picker overlay's box: opaque backing over the table, inside
    /// the window and clear of the detail panel and footer.
    pub fn picker_box() -> [f32; 4] {
        picker_box()
    }

    /// Keep the frame centred at the full-screen size for the current
    /// canvas (open, resize, every draw).
    pub fn sync_frame(&mut self) {
        let [screen_w, screen_h] = screen();
        self.frame.set_width(width());
        self.frame.position = [((screen_w - width()) / 2.0).max(0.0).floor(), ((screen_h - height()) / 2.0).max(0.0).floor()];
    }

    /// Esc inside the window: close the picker first, then drop field
    /// focus. False = nothing local to undo, the caller closes the
    /// window through the normal Esc order. Esc/close always work,
    /// loading or not.
    pub fn escape(&mut self) -> bool {
        if self.picker.is_some() {
            self.picker = None;
            true
        } else if self.focus.is_some() {
            self.focus = None;
            true
        } else {
            false
        }
    }

    pub fn close(&mut self) {
        self.frame.open = false;
        self.focus = None;
        self.picker = None;
        self.pending_intent = None;
        self.preview_lines.clear();
    }

    fn can(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|code| code == capability)
    }

    /// Rail categories: the server's metadata when sent, else built-ins.
    pub fn categories(&self) -> Vec<(String, String)> {
        if self.server_categories.is_empty() {
            CATEGORIES.iter().map(|(code, label)| ((*code).to_owned(), (*label).to_owned())).collect()
        } else {
            self.server_categories.clone()
        }
    }

    /// The intent that loads the current section, honouring server
    /// search only when the server advertised it. Blank search is
    /// browse-all in both contracts — never an error, never a crash.
    pub fn load_intent(&self) -> String {
        if self.tab == Tab::Browse && self.can("search") {
            let currency = match &self.filter {
                Filter::Currency(code) => code.as_str(),
                _ => "all",
            };
            return format!("browse\t{}\t{}\t{}\t{}", self.search.trim(), self.category, currency, self.sort.code());
        }
        self.tab.load_intent(&self.search)
    }

    fn mark_loading(&mut self, intent: &str) {
        // The catalogue refresh runs under the open picker; everything
        // else replaces the snapshot, so the work area says so.
        if intent != "currencies" {
            self.phase = Phase::Loading;
        }
    }

    fn currency(&self, code: &str) -> Option<&Currency> {
        self.currencies.iter().find(|currency| currency.code == code)
    }

    fn pay_currency(&self) -> &Currency {
        // The catalogue always holds zeny; a vanished choice falls back
        // to it for display, and `payment_tail` still refuses to send.
        self.currency(&self.pay_currency).unwrap_or(&self.currencies[0])
    }

    /// One ZC data line. BEGIN opens the window on that tab with a
    /// fresh snapshot; ROW appends; END is a no-op marker. The one
    /// exception is the `currencies` answer: its BEGIN/ROW currency/
    /// ROW balance/END updates the catalogue and balances in place —
    /// tab, rows, selection and the open picker all survive it, and
    /// it never reopens a closed window. The catalogue also survives
    /// every tab snapshot, so balances stay visible between fetches.
    pub fn apply_line(&mut self, line: &str) {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.first().copied() {
            Some("BEGIN") if fields.len() >= 3 && fields[1] == "currencies" => {
                self.status = fields[2].to_owned();
                self.currencies_loaded = true;
                // The snapshot is the whole word: anything it does not
                // re-enable is not accepted, and balances it does not
                // restate are unknown again. Barter has no catalogue
                // row; the answered snapshot itself proves the server
                // speaks multi-currency, so barter_<item id> is on.
                for currency in &mut self.currencies {
                    currency.enabled = currency.code == "barter";
                    currency.balance = None;
                }
            }
            // Full-screen metadata blocks: they update the open window
            // in place and never reopen a closed one.
            Some("BEGIN") if fields.len() >= 2 && fields[1] == "categories" => {
                self.server_categories.clear();
                self.reading = Some("categories");
            }
            Some("BEGIN") if fields.len() >= 2 && fields[1] == "capabilities" => {
                self.capabilities.clear();
                self.reading = Some("capabilities");
            }
            Some("BEGIN") if fields.len() >= 2 && fields[1] == "detail" => {
                self.detail_lines.clear();
                self.reading = Some("detail");
            }
            Some("BEGIN") if fields.len() >= 3 && fields[1] == "preview" => {
                self.preview_lines.clear();
                self.reading = Some("preview");
                self.status = fields[2].to_owned();
                self.phase = Phase::Ready;
            }
            Some("BEGIN") if fields.len() >= 3 && fields[1] == "error" => {
                self.phase = Phase::Error(fields[2].to_owned());
                self.status = fields[2].to_owned();
                self.pending_intent = None;
                self.preview_lines.clear();
                self.reading = None;
            }
            Some("ERR") if fields.len() >= 2 => {
                self.phase = Phase::Error(fields[1].to_owned());
                self.status = fields[1].to_owned();
                self.pending_intent = None;
                self.preview_lines.clear();
            }
            Some("BEGIN") if fields.len() >= 3 => {
                if let Some(tab) = Tab::from_name(fields[1]) {
                    self.tab = tab;
                }
                self.status = fields[2].to_owned();
                self.rows.clear();
                self.selected = None;
                self.scroll = 0;
                self.picker = None;
                self.detail_lines.clear();
                self.preview_lines.clear();
                self.pending_intent = None;
                self.reading = None;
                self.phase = Phase::Loading;
                self.frame.open = true;
                self.frame.minimized = false;
                self.sync_frame();
            }
            // ROW currency <code> <item_id> <label> <enabled>
            // <tax_percent> <kind> <max_price>
            Some("ROW") if fields.len() >= 9 && fields[1] == "currency" => {
                let code = fields[2].trim();
                if code.is_empty() || code.len() > 32 {
                    return;
                }
                let balance = self.currency(code).and_then(|known| known.balance);
                let currency = Currency {
                    code: code.to_owned(),
                    item_id: fields[3].parse().unwrap_or(0),
                    label: fields[4].chars().take(48).collect(),
                    enabled: fields[5] != "0",
                    tax_percent: fields[6].parse().unwrap_or(0),
                    kind: fields[7].trim().to_owned(),
                    max_price: fields[8].parse().unwrap_or(0),
                    balance,
                };
                match self.currencies.iter_mut().find(|known| known.code == currency.code) {
                    Some(known) => *known = currency,
                    None => {
                        // Keep the barter pseudo-entry last.
                        let at = self.currencies.iter().position(|known| known.code == "barter").unwrap_or(self.currencies.len());
                        self.currencies.insert(at, currency);
                    }
                }
            }
            // ROW balance <code> <item_id> <label> <amount> 0 <kind> 0
            Some("ROW") if fields.len() >= 9 && fields[1] == "balance" => {
                let code = fields[2].trim();
                if code.is_empty() || code.len() > 32 {
                    return;
                }
                let amount: u64 = fields[5].parse().unwrap_or(0);
                match self.currencies.iter_mut().find(|known| known.code == code) {
                    Some(known) => known.balance = Some(amount),
                    None => {
                        let at = self.currencies.iter().position(|known| known.code == "barter").unwrap_or(self.currencies.len());
                        self.currencies.insert(
                            at,
                            Currency {
                                code: code.to_owned(),
                                item_id: fields[3].parse().unwrap_or(0),
                                label: fields[4].chars().take(48).collect(),
                                kind: fields[7].trim().to_owned(),
                                balance: Some(amount),
                                enabled: false,
                                tax_percent: 0,
                                max_price: 0,
                            },
                        );
                    }
                }
            }
            // ROW category <code> <label> <count>
            Some("ROW") if self.reading == Some("categories") && fields.len() >= 4 && fields[1] == "category" => {
                let code = fields[2].trim();
                if !code.is_empty() && code.len() <= 32 && self.server_categories.len() < 14 {
                    let count: u64 = fields.get(4).and_then(|value| value.parse().ok()).unwrap_or(0);
                    let label = if count > 0 { format!("{} ({})", fields[3], group(count)) } else { fields[3].to_owned() };
                    self.server_categories.push((code.to_owned(), label.chars().take(40).collect()));
                }
            }
            // ROW capability <code>
            Some("ROW") if self.reading == Some("capabilities") && fields.len() >= 3 && fields[1] == "capability" => {
                let code = fields[2].trim();
                if !code.is_empty() && code.len() <= 32 && !self.capabilities.iter().any(|known| known == code) {
                    self.capabilities.push(code.to_owned());
                }
            }
            // ROW detail <free text...> (detail and preview blocks)
            Some("ROW") if matches!(self.reading, Some("detail") | Some("preview")) && fields.len() >= 3 && fields[1] == "detail" => {
                let text = fields[2..].join(" ").chars().take(160).collect::<String>();
                if self.reading == Some("preview") {
                    self.preview_lines.push(text);
                } else {
                    self.detail_lines.push(text);
                }
            }
            Some("ROW") => {
                if let Some(row) = Row::parse(&fields) {
                    self.rows.push(row);
                }
            }
            Some("END") => {
                self.reading = None;
                if self.phase == Phase::Loading {
                    self.phase = Phase::Ready;
                }
                if self.tab == Tab::Claims {
                    self.claims_badge = self.rows.len();
                }
            }
            _ => {}
        }
    }

    /// Row indices as shown: filter, then the honest sort. Price sorts
    /// group by currency (first-seen group order) and compare only
    /// inside a group; rows without a price sink to their group's end.
    fn view(&self) -> Vec<usize> {
        // Price bounds compare amounts, so they only apply inside one
        // chosen currency — with "all currencies" a bound would pretend
        // 100 Mora Coins and 100z are comparable. They never convert.
        let single_currency = matches!(self.filter, Filter::Currency(_));
        let min_price = if single_currency { self.min_price.trim().parse::<u64>().ok() } else { None };
        let max_price = if single_currency { self.max_price.trim().parse::<u64>().ok() } else { None };
        let refine_min = self.refine_min.trim().parse::<u32>().ok();
        let local_search = if self.tab == Tab::Browse { String::new() } else { self.search.trim().to_lowercase() };
        let mut view: Vec<usize> = (0..self.rows.len())
            .filter(|&index| {
                let row = &self.rows[index];
                self.filter.accepts(row, &self.currencies)
                    && (self.category == "all" || row.category_code() == self.category)
                    && min_price.is_none_or(|min| row.price >= min)
                    && max_price.is_none_or(|max| row.price <= max)
                    && refine_min.is_none_or(|min| row.refine >= min)
                    && (local_search.is_empty() || row.name.to_lowercase().contains(&local_search) || row.item_id.to_string() == local_search)
            })
            .collect();
        match self.sort {
            Sort::Server => {}
            Sort::Quantity => view.sort_by(|&a, &b| self.rows[b].amount.cmp(&self.rows[a].amount).then(a.cmp(&b))),
            Sort::Name => view.sort_by(|&a, &b| self.rows[a].name.to_lowercase().cmp(&self.rows[b].name.to_lowercase()).then(a.cmp(&b))),
            Sort::PriceLow | Sort::PriceHigh => {
                let mut groups: Vec<&str> = Vec::new();
                for &index in &view {
                    if !groups.contains(&self.rows[index].currency_code.as_str()) {
                        groups.push(&self.rows[index].currency_code);
                    }
                }
                let rank = |index: usize| groups.iter().position(|code| *code == self.rows[index].currency_code).unwrap_or(usize::MAX);
                view.sort_by(|&a, &b| {
                    rank(a).cmp(&rank(b)).then_with(|| {
                        let (pa, pb) = (self.rows[a].price, self.rows[b].price);
                        match (pa == 0, pb == 0) {
                            (true, true) => a.cmp(&b),
                            (true, false) => std::cmp::Ordering::Greater,
                            (false, true) => std::cmp::Ordering::Less,
                            (false, false) if self.sort == Sort::PriceLow => pa.cmp(&pb).then(a.cmp(&b)),
                            (false, false) => pb.cmp(&pa).then(a.cmp(&b)),
                        }
                    })
                });
            }
        }
        view
    }

    fn price_field_label(&self) -> String {
        let currency = self.pay_currency();
        match currency.code.as_str() {
            "zeny" => "Price each (z)".to_owned(),
            "barter" => "Barter qty each".to_owned(),
            _ => format!("Qty each ({})", currency.label),
        }
    }

    /// Rail filter fields sit under the categories; the search box
    /// tops the work area; publish/buy fields live in the detail
    /// panel. (field, label, corner, width); labels above the boxes,
    /// except the rail's compact ones to their left in draw.
    fn filter_y() -> f32 {
        CATEGORY_Y + 9.0 * CATEGORY_H + 26.0
    }

    fn fields(&self) -> Vec<(Field, String, [f32; 2], f32)> {
        let barter = self.pay_currency == "barter";
        let fy = Self::filter_y();
        let mut fields = vec![
            (Field::MinPrice, "Min price".to_owned(), [RAIL_X + 76.0, fy + 62.0], 64.0),
            (Field::MaxPrice, "Max".to_owned(), [RAIL_X + 148.0, fy + 62.0], 68.0),
            (Field::RefineMin, "Refine +".to_owned(), [RAIL_X + 76.0, fy + 84.0], 64.0),
        ];
        let search_label = match self.tab {
            Tab::Browse => "Search name or item ID (empty = browse all)",
            _ => "Filter this list by name or item ID",
        };
        fields.push((Field::Search, search_label.to_owned(), [RIGHT_X, SEARCH_Y], right_w() - 248.0));
        let dy = detail_y();
        match self.tab {
            Tab::Browse | Tab::Orders => {
                fields.push((Field::Qty, "Qty".to_owned(), [RIGHT_X + 8.0, dy + 108.0], 70.0));
            }
            _ => {}
        }
        match self.tab {
            Tab::Sell => {
                fields.push((Field::Qty, "Qty".to_owned(), [RIGHT_X + 8.0, dy + 108.0], 70.0));
                fields.push((Field::Price, self.price_field_label(), [RIGHT_X + 86.0, dy + 108.0], 150.0));
                if barter {
                    fields.push((Field::PayItem, "Paid in item ID".to_owned(), [RIGHT_X + 244.0, dy + 108.0], 120.0));
                }
            }
            Tab::Orders => {
                fields.push((Field::Item, "Item ID (new order)".to_owned(), [RIGHT_X + 86.0, dy + 108.0], 120.0));
                fields.push((Field::Price, self.price_field_label(), [RIGHT_X + 214.0, dy + 108.0], 130.0));
                if barter {
                    fields.push((Field::PayItem, "Paid in item ID".to_owned(), [RIGHT_X + 352.0, dy + 108.0], 110.0));
                }
            }
            _ => {}
        }
        fields
    }

    fn field_text(&self, field: Field) -> &str {
        match field {
            Field::Search => &self.search,
            Field::Item => &self.item,
            Field::Qty => &self.qty,
            Field::Price => &self.price,
            Field::PayItem => &self.pay_item,
            Field::MinPrice => &self.min_price,
            Field::MaxPrice => &self.max_price,
            Field::RefineMin => &self.refine_min,
        }
    }

    fn primary_label(&self) -> Option<&'static str> {
        if self.pending_intent.is_some() && !self.preview_lines.is_empty() {
            return Some("Confirm");
        }
        match self.tab {
            Tab::Browse => Some("Buy"),
            Tab::Sell => Some("Publish listing"),
            Tab::Orders => Some("Sell / Create order"),
            Tab::Mine => Some("Cancel listing"),
            Tab::Claims => Some("Claim"),
            Tab::History => None,
        }
    }

    fn secondary_label(&self) -> Option<&'static str> {
        match self.tab {
            Tab::Browse => Some("Search"),
            Tab::Orders => Some("Cancel my order"),
            Tab::Claims => Some("Claim all"),
            _ => None,
        }
    }

    fn primary_box() -> ([f32; 2], f32) {
        ([width() - 8.0 - 168.0, detail_y() + DETAIL_H - 26.0], 168.0)
    }

    fn secondary_box() -> ([f32; 2], f32) {
        ([width() - 8.0 - 168.0 - 140.0, detail_y() + DETAIL_H - 26.0], 132.0)
    }

    fn refresh_box() -> ([f32; 2], f32) {
        ([width() - 8.0 - 104.0, SEARCH_Y], 104.0)
    }

    fn search_box() -> ([f32; 2], f32) {
        ([width() - 8.0 - 104.0 - 112.0, SEARCH_Y], 104.0)
    }

    /// Rail section buttons (the old tabs, stacked).
    fn tab_box(index: usize) -> ([f32; 2], [f32; 2]) {
        ([RAIL_X, SECTION_Y + index as f32 * (SECTION_H + 2.0)], [RAIL_W, SECTION_H])
    }

    fn category_box(index: usize) -> ([f32; 2], [f32; 2]) {
        ([RAIL_X, CATEGORY_Y + index as f32 * CATEGORY_H], [RAIL_W, CATEGORY_H])
    }

    fn clear_filters_box() -> ([f32; 2], [f32; 2]) {
        ([RAIL_X, Self::filter_y() + 106.0], [RAIL_W, CONTROL_H])
    }

    /// Rail controls: (hit, corner, width, label). Sell/Orders pick the
    /// currency for what they create; the other sections filter rows.
    /// Sort is everywhere rows are listed.
    fn controls(&self) -> Vec<(Hit, [f32; 2], f32, String)> {
        let currency = self.pay_currency();
        let fy = Self::filter_y();
        let picker = match self.tab {
            Tab::Sell | Tab::Orders => {
                (Hit::CurrencyPicker, format!("Paid in: {}{}", currency.label, if currency.enabled { "" } else { " (not enabled yet)" }))
            }
            _ => (Hit::FilterPicker, format!("Currency: {}", self.filter.label(&self.currencies))),
        };
        vec![(picker.0, [RAIL_X, fy], RAIL_W, picker.1), (Hit::SortCycle, [RAIL_X, fy + 22.0], RAIL_W, self.sort.label().to_owned())]
    }

    /// Active-filter chips over the table: (hit, corner, width, label).
    fn chips(&self) -> Vec<(Hit, [f32; 2], f32, String)> {
        let mut chips = Vec::new();
        let mut x = RIGHT_X;
        if self.category != "all" {
            let label = self.categories().into_iter().find(|(code, _)| *code == self.category).map_or_else(|| self.category.clone(), |(_, label)| label);
            let text = format!("{label}  x");
            let w = (text.len() as f32 * 7.0 + 18.0).min(220.0);
            chips.push((Hit::ClearCategory, [x, CHIPS_Y], w, text));
            x += w + 6.0;
        }
        if self.filter != Filter::All {
            let text = format!("{}  x", self.filter.label(&self.currencies));
            let w = (text.len() as f32 * 7.0 + 18.0).min(240.0);
            chips.push((Hit::ClearCurrency, [x, CHIPS_Y], w, text));
            x += w + 6.0;
        }
        if !self.search.trim().is_empty() {
            let text = format!("\"{}\"  x", self.search.trim());
            let w = (text.len() as f32 * 7.0 + 18.0).min(260.0);
            chips.push((Hit::ClearFilters, [x, CHIPS_Y], w, text));
        }
        chips
    }

    fn row_box(visible: usize) -> ([f32; 2], [f32; 2]) {
        ([RIGHT_X, LIST_Y + visible as f32 * ROW_H], [right_w() - 24.0, ROW_H])
    }

    /// Table columns (x offsets inside the work area): item, qty,
    /// unit price in its currency, total for the row, seller/note,
    /// time left. Totals stay in the row's own currency.
    fn columns() -> [f32; 6] {
        let w = right_w();
        [RIGHT_X + 4.0, RIGHT_X + w * 0.34, RIGHT_X + w * 0.41, RIGHT_X + w * 0.60, RIGHT_X + w * 0.80, RIGHT_X + w - 72.0]
    }

    /// Picker entries: for Pay, one per currency; for Filter, All +
    /// each kind present + one per currency + any row currency the
    /// catalogue does not know (a `barter_<item id>` in the rows).
    fn picker_entries(&self) -> Vec<PickerEntry> {
        match self.picker {
            Some(PickerFor::Pay) => self.currencies.iter().map(|currency| PickerEntry::Pay(currency.code.clone())).collect(),
            Some(PickerFor::Filter) => {
                let mut entries = vec![PickerEntry::All];
                for (kind, _) in KINDS {
                    let present = self.currencies.iter().any(|currency| currency.kind == kind)
                        || (kind == "barter" && self.rows.iter().any(|row| row.currency_code.starts_with("barter_")));
                    if present {
                        entries.push(PickerEntry::Category(kind.to_owned()));
                    }
                }
                entries.extend(self.currencies.iter().map(|currency| PickerEntry::Currency(currency.code.clone())));
                for row in &self.rows {
                    if self.currency(&row.currency_code).is_none() && !entries.contains(&PickerEntry::Currency(row.currency_code.clone())) {
                        entries.push(PickerEntry::Currency(row.currency_code.clone()));
                    }
                }
                entries
            }
            None => Vec::new(),
        }
    }

    fn picker_entry_label(&self, entry: &PickerEntry) -> String {
        match entry {
            PickerEntry::Pay(code) | PickerEntry::Currency(code) => match self.currency(code) {
                Some(currency) => currency.picker_label(),
                None if code.starts_with("barter_") => format!("[Barter item] item {}", &code["barter_".len()..]),
                None => code.clone(),
            },
            PickerEntry::All => "All currencies".to_owned(),
            PickerEntry::Category(kind) => {
                let label = KINDS.iter().find(|(name, _)| name == kind).map_or(kind.as_str(), |(_, label)| *label);
                format!("All {label}")
            }
        }
    }

    fn picker_row_box(visible: usize) -> ([f32; 2], [f32; 2]) {
        let [x, y, w, _] = picker_box();
        ([x + 4.0, y + 20.0 + visible as f32 * ROW_H], [w - 28.0, ROW_H])
    }

    pub fn hit(&self, cursor: [f32; 2]) -> Option<Hit> {
        if !self.frame.open {
            return None;
        }
        let local = [cursor[0] - self.frame.position[0], cursor[1] - self.frame.position[1]];
        let height = if self.frame.minimized { TITLE_HEIGHT } else { height() };
        if !contains([0.0, 0.0], [width(), height], local) {
            return None;
        }
        // Title buttons at the live full-screen width.
        if contains([width() - 14.0, 3.0], [11.0, 11.0], local) {
            return Some(Hit::Title(TitleHit::Close));
        }
        if contains([width() - 29.0, 3.0], [11.0, 11.0], local) {
            return Some(Hit::Title(TitleHit::Minimize));
        }
        if local[1] < TITLE_HEIGHT {
            return Some(Hit::Title(TitleHit::Title));
        }
        if self.frame.minimized {
            return Some(Hit::Window);
        }
        // The picker overlay takes clicks first while it is open.
        if self.picker.is_some() {
            let [px, py, pw, ph] = picker_box();
            if contains([px + pw - 24.0, py + 20.0], [20.0, 20.0], local) {
                return Some(Hit::PickerUp);
            }
            if contains([px + pw - 24.0, py + ph - 24.0], [20.0, 20.0], local) {
                return Some(Hit::PickerDown);
            }
            for visible in 0..PICKER_VISIBLE {
                let (corner, size) = Self::picker_row_box(visible);
                if contains(corner, size, local) {
                    return Some(Hit::PickerRow(visible));
                }
            }
            if contains([px, py], [pw, ph], local) {
                return Some(Hit::Window);
            }
        }
        for index in 0..TABS.len() {
            let (corner, size) = Self::tab_box(index);
            if contains(corner, size, local) {
                return Some(Hit::Tab(index));
            }
        }
        for index in 0..self.categories().len().min(9) {
            let (corner, size) = Self::category_box(index);
            if contains(corner, size, local) {
                return Some(Hit::Category(index));
            }
        }
        let (corner, size) = Self::clear_filters_box();
        if contains(corner, size, local) {
            return Some(Hit::ClearFilters);
        }
        for (hit, corner, chip_w, _) in self.chips() {
            if contains(corner, [chip_w, CONTROL_H], local) {
                return Some(hit);
            }
        }
        let (corner, refresh_w) = Self::refresh_box();
        if contains(corner, [refresh_w, SEARCH_H], local) {
            return Some(Hit::Refresh);
        }
        if self.secondary_label() == Some("Search") {
            let (corner, search_w) = Self::search_box();
            if contains(corner, [search_w, SEARCH_H], local) {
                return Some(Hit::Secondary);
            }
        }
        for (field, _, corner, field_w) in self.fields() {
            if contains(corner, [field_w, FIELD_H], local) {
                return Some(Hit::Field(field));
            }
        }
        for (hit, corner, control_w, _) in self.controls() {
            if contains(corner, [control_w, CONTROL_H], local) {
                return Some(hit);
            }
        }
        if self.primary_label().is_some() {
            let (corner, primary_w) = Self::primary_box();
            if contains(corner, [primary_w, 20.0], local) {
                return Some(Hit::Primary);
            }
        }
        if self.secondary_label().is_some() && self.secondary_label() != Some("Search") {
            let (corner, secondary_w) = Self::secondary_box();
            if contains(corner, [secondary_w, 20.0], local) {
                return Some(Hit::Secondary);
            }
        }
        // Scroll arrows at the table's right edge.
        let visible = visible_rows();
        if contains([width() - 28.0, LIST_Y], [20.0, 20.0], local) {
            return Some(Hit::ScrollUp);
        }
        if contains([width() - 28.0, LIST_Y + visible as f32 * ROW_H - 20.0], [20.0, 20.0], local) {
            return Some(Hit::ScrollDown);
        }
        for row in 0..visible {
            let (corner, size) = Self::row_box(row);
            if contains(corner, size, local) {
                return Some(Hit::Row(row));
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

    /// The currency tail for a create intent, or a local refusal.
    /// Zeny keeps the exact v1 intent (empty tail; absent code
    /// defaults to zeny server-side). Any other currency appends one
    /// trailing `currency_code` — `barter_<item id>` for barter — and
    /// is only sent once the server's `currencies` snapshot enabled
    /// it: never silently priced in zeny instead.
    fn payment_tail(&mut self, price: u64) -> Option<String> {
        let Some(currency) = self.currency(&self.pay_currency).cloned() else {
            self.status = "That currency is no longer in the catalogue, so nothing was sent. Pick another currency.".to_owned();
            return None;
        };
        if currency.code == "zeny" {
            if self.currencies_loaded && !currency.enabled {
                self.status = "Zeny pricing is disabled by the server right now, so nothing was sent.".to_owned();
                return None;
            }
            if currency.max_price > 0 && price > currency.max_price {
                self.status = format!("Price is over the {} maximum of {} each.", currency.label, group(currency.max_price));
                return None;
            }
            return Some(String::new());
        }
        if !self.currencies_loaded || !currency.enabled {
            self.status = format!(
                "{} is not enabled by the server yet, so nothing was sent. Open the currency picker to load the catalogue, or pick Zeny.",
                currency.label
            );
            return None;
        }
        if currency.max_price > 0 && price > currency.max_price {
            self.status = format!("Price is over the {} maximum of {} each.", currency.label, group(currency.max_price));
            return None;
        }
        if currency.code == "barter" {
            return match self.number(Field::PayItem) {
                Some(item) => Some(format!("\tbarter_{item}")),
                None => {
                    self.status = "Barter needs the item ID you want to be paid in.".to_owned();
                    None
                }
            };
        }
        if currency.code.len() > 32 || !currency.code.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
            self.status = format!("{} has a currency code the server would refuse, so nothing was sent.", currency.label);
            return None;
        }
        Some(format!("\t{}", currency.code))
    }

    /// The primary button's intent, or a local status refusal. Local
    /// checks are UX only; the server re-validates everything.
    fn primary_intent(&mut self) -> Option<String> {
        // A server preview is awaiting its confirming click.
        if let Some(intent) = self.pending_intent.take() {
            if !self.preview_lines.is_empty() {
                self.preview_lines.clear();
                self.mark_loading(&intent);
                return Some(intent);
            }
        }
        let intent = self.primary_action()?;
        // With the preview capability, buy/publish/order first ask the
        // server for an authoritative preview; the action itself is
        // only sent on Confirm. Without it, v1 behaviour byte for byte.
        if self.can("preview") {
            let preview = match intent.split('\t').next() {
                Some("buy") => Some(intent.replacen("buy", "buy_preview", 1)),
                Some("list") => Some(intent.replacen("list", "publish_preview", 1)),
                Some("order_create") => Some(intent.replacen("order_create", "order_preview", 1)),
                _ => None,
            };
            if let Some(preview) = preview {
                self.pending_intent = Some(intent);
                self.preview_lines.clear();
                self.status = "Asking the server for a preview...".to_owned();
                self.mark_loading(&preview);
                return Some(preview);
            }
        }
        self.mark_loading(&intent);
        Some(intent)
    }

    fn primary_action(&mut self) -> Option<String> {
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
            Tab::Sell => match (self.selected_row().map(|row| (row.id, row.kind.clone())), self.number(Field::Qty), self.number(Field::Price)) {
                (Some((id, kind)), Some(qty), Some(price)) if kind == "inv" => {
                    let tail = self.payment_tail(price)?;
                    Some(format!("list\t{id}\t{qty}\t{price}{tail}"))
                }
                (None, _, _) => {
                    self.status = "Select an inventory item first.".to_owned();
                    None
                }
                _ => {
                    self.status = "Enter quantity and price.".to_owned();
                    None
                }
            },
            Tab::Orders => match self.selected_row().map(|row| (row.id, row.kind.clone())) {
                // A selected stranger's order sells into it; otherwise the
                // fields create a new buy order.
                Some((id, kind)) if kind == "order" => match self.number(Field::Qty) {
                    Some(qty) => Some(format!("order_sell\t{id}\t{qty}")),
                    None => {
                        self.status = "Enter a quantity to sell.".to_owned();
                        None
                    }
                },
                _ => match (self.number(Field::Item), self.number(Field::Qty), self.number(Field::Price)) {
                    (Some(item), Some(qty), Some(price)) => {
                        let tail = self.payment_tail(price)?;
                        Some(format!("order_create\t{item}\t{qty}\t{price}{tail}"))
                    }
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
        let intent = match self.tab {
            Tab::Browse => Some(self.load_intent()),
            Tab::Orders => match self.selected_row() {
                Some(row) if row.kind == "myorder" => Some(format!("order_cancel\t{}", row.id)),
                _ => {
                    self.status = "Select one of your buy orders (marked Yours) first.".to_owned();
                    None
                }
            },
            Tab::Claims => Some("claim_all".to_owned()),
            _ => None,
        };
        if let Some(intent) = &intent {
            self.mark_loading(intent);
        }
        intent
    }

    fn pick(&mut self, visible: usize) {
        let Some(entry) = self.picker_entries().get(self.picker_scroll + visible).cloned() else { return };
        match entry {
            PickerEntry::Pay(code) => {
                let Some(currency) = self.currency(&code).cloned() else { return };
                self.pay_currency = currency.code.clone();
                self.status = if currency.code == "zeny" {
                    format!("Priced in zeny. Sale tax {}%.", currency.tax_percent)
                } else if !currency.enabled {
                    format!("{} selected. The server has not enabled it yet, so listings in it cannot be sent.", currency.label)
                } else if currency.kind == "cosmetic_credit" {
                    "Cosmetic Credits price costume items only, at 0% tax; the server validates the item. They never convert to zeny or earned credits."
                        .to_owned()
                } else if currency.kind == "earned_credit" {
                    format!(
                        "Earned Credits come from playing and are not bought. Sale tax {}%. They never convert to zeny or cosmetic credits.",
                        currency.tax_percent
                    )
                } else if currency.code == "barter" {
                    "Barter: name the item ID you want to be paid in, and how many per unit. Sale tax 5%.".to_owned()
                } else {
                    format!(
                        "Priced in {}. Sale tax {}%, max {} each. No conversion to other currencies exists.",
                        currency.label,
                        currency.tax_percent,
                        group(currency.max_price)
                    )
                };
            }
            PickerEntry::All => {
                self.filter = Filter::All;
                self.scroll = 0;
                self.selected = None;
            }
            PickerEntry::Category(kind) => {
                self.filter = Filter::Category(kind);
                self.scroll = 0;
                self.selected = None;
            }
            PickerEntry::Currency(code) => {
                self.filter = Filter::Currency(code);
                self.scroll = 0;
                self.selected = None;
            }
        }
        self.picker = None;
        self.focus = None;
    }

    /// A click: returns the intent to send, if any. Title close/minimize
    /// and selection/scroll/picker stay local.
    pub fn click(&mut self, hit: Hit) -> Option<String> {
        match hit {
            Hit::Title(title) => {
                self.frame.click_title(title);
                if !self.frame.open {
                    self.focus = None;
                    self.picker = None;
                }
                None
            }
            Hit::Tab(index) => {
                let tab = [Tab::Browse, Tab::Sell, Tab::Orders, Tab::Mine, Tab::Claims, Tab::History][index.min(5)];
                self.tab = tab;
                self.focus = None;
                self.picker = None;
                self.pending_intent = None;
                self.preview_lines.clear();
                let intent = self.load_intent();
                self.mark_loading(&intent);
                Some(intent)
            }
            Hit::Category(index) => {
                if let Some((code, _)) = self.categories().get(index).cloned() {
                    self.category = code;
                    self.scroll = 0;
                    self.selected = None;
                    self.detail_lines.clear();
                }
                self.focus = None;
                self.picker = None;
                // Server search re-queries; otherwise the category
                // filters this snapshot locally, no round trip.
                if self.tab == Tab::Browse && self.can("search") {
                    let intent = self.load_intent();
                    self.mark_loading(&intent);
                    Some(intent)
                } else {
                    None
                }
            }
            Hit::ClearCategory => {
                self.category = "all".to_owned();
                self.scroll = 0;
                None
            }
            Hit::ClearCurrency => {
                self.filter = Filter::All;
                self.scroll = 0;
                None
            }
            Hit::ClearFilters => {
                self.category = "all".to_owned();
                self.filter = Filter::All;
                self.search.clear();
                self.min_price.clear();
                self.max_price.clear();
                self.refine_min.clear();
                self.sort = Sort::Server;
                self.scroll = 0;
                self.selected = None;
                self.focus = None;
                self.picker = None;
                if self.tab == Tab::Browse {
                    let intent = self.load_intent();
                    self.mark_loading(&intent);
                    Some(intent)
                } else {
                    None
                }
            }
            Hit::Field(field) => {
                self.focus = Some(field);
                self.picker = None;
                None
            }
            Hit::CurrencyPicker | Hit::FilterPicker => {
                let want = if hit == Hit::CurrencyPicker { PickerFor::Pay } else { PickerFor::Filter };
                let opening = self.picker != Some(want);
                self.picker = if opening { Some(want) } else { None };
                self.picker_scroll = 0;
                self.focus = None;
                // Refresh the catalogue + balances under the open
                // picker; its snapshot preserves tab, rows and picker.
                if opening { Some("currencies".to_owned()) } else { None }
            }
            Hit::PickerRow(visible) => {
                self.pick(visible);
                None
            }
            Hit::PickerUp => {
                self.picker_scroll = self.picker_scroll.saturating_sub(PICKER_VISIBLE);
                None
            }
            Hit::PickerDown => {
                if self.picker_scroll + PICKER_VISIBLE < self.picker_entries().len() {
                    self.picker_scroll += PICKER_VISIBLE;
                }
                None
            }
            Hit::SortCycle => {
                self.sort = self.sort.next();
                self.scroll = 0;
                self.picker = None;
                if self.tab == Tab::Browse && self.can("search") {
                    let intent = self.load_intent();
                    self.mark_loading(&intent);
                    Some(intent)
                } else {
                    None
                }
            }
            Hit::Row(visible) => {
                if let Some(&index) = self.view().get(self.scroll + visible) {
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
                self.picker = None;
                self.pending_intent = None;
                self.preview_lines.clear();
                self.detail_lines.clear();
                // Server detail only when advertised; the local detail
                // panel already shows the snapshot either way.
                match self.selected_row() {
                    Some(row) if self.can("detail") => Some(format!("detail\t{}", row.id)),
                    _ => None,
                }
            }
            Hit::Primary => self.primary_intent(),
            Hit::Secondary => self.secondary_intent(),
            Hit::Refresh => {
                let intent = self.load_intent();
                self.mark_loading(&intent);
                Some(intent)
            }
            Hit::ScrollUp => {
                self.scroll = self.scroll.saturating_sub(visible_rows());
                None
            }
            Hit::ScrollDown => {
                if self.scroll + visible_rows() < self.view().len() {
                    self.scroll += visible_rows();
                }
                None
            }
            Hit::Window => {
                self.focus = None;
                self.picker = None;
                None
            }
        }
    }

    pub fn wheel(&mut self, lines: i32) {
        if self.picker.is_some() {
            if lines > 0 {
                self.picker_scroll = self.picker_scroll.saturating_sub(lines as usize);
            } else if lines < 0 {
                let max = self.picker_entries().len().saturating_sub(PICKER_VISIBLE);
                self.picker_scroll = (self.picker_scroll + (-lines) as usize).min(max);
            }
            return;
        }
        if lines > 0 {
            self.scroll = self.scroll.saturating_sub(lines as usize);
        } else if lines < 0 {
            let max = self.view().len().saturating_sub(visible_rows());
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
            Field::PayItem => (&mut self.pay_item, 10, true),
            Field::MinPrice => (&mut self.min_price, 12, true),
            Field::MaxPrice => (&mut self.max_price, 12, true),
            Field::RefineMin => (&mut self.refine_min, 2, true),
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
            Field::PayItem => self.pay_item.pop(),
            Field::MinPrice => self.min_price.pop(),
            Field::MaxPrice => self.max_price.pop(),
            Field::RefineMin => self.refine_min.pop(),
        };
    }

    /// Enter in a field: search on Browse's search box, else the primary action.
    pub fn enter(&mut self) -> Option<String> {
        if self.focus == Some(Field::Search) {
            if self.tab != Tab::Browse {
                self.scroll = 0;
                return None;
            }
            let intent = self.load_intent();
            self.mark_loading(&intent);
            return Some(intent);
        }
        if matches!(self.focus, Some(Field::MinPrice | Field::MaxPrice | Field::RefineMin)) {
            self.scroll = 0;
            self.focus = None;
            return None;
        }
        self.primary_intent()
    }

    /// The balances line: earned and cosmetic credits stay visibly
    /// separate, Blacksmith Blessing and the chosen currency beside
    /// them. Unknown is "—" (the server has not sent it), never a
    /// guessed zero. Opening the picker refreshes these.
    /// Rail balances, one per line: zeny, earned and cosmetic credits
    /// visibly separate, Blacksmith Blessing and the chosen currency.
    fn balances_lines(&self) -> Vec<String> {
        let show = |code: &str| match self.currency(code) {
            Some(currency) => format!("{}: {}", currency.label, currency.balance.map_or_else(|| "—".to_owned(), group)),
            None => String::new(),
        };
        let mut lines = vec![show("zeny"), show("earned_credit"), show("cosmetic_credit")];
        if !["zeny", "earned_credit", "cosmetic_credit", "barter"].contains(&self.pay_currency.as_str()) {
            lines.push(show(&self.pay_currency));
        } else {
            lines.push(show("blacksmith_blessing"));
        }
        lines.retain(|line| !line.is_empty());
        lines
    }

    fn balances_line(&self) -> String {
        let show = |code: &str| match self.currency(code) {
            Some(currency) => format!("{}: {}", currency.label, currency.balance.map_or_else(|| "—".to_owned(), group)),
            None => String::new(),
        };
        let mut parts = vec![show("earned_credit"), show("cosmetic_credit"), show("blacksmith_blessing")];
        if !["zeny", "earned_credit", "cosmetic_credit", "blacksmith_blessing", "barter"].contains(&self.pay_currency.as_str()) {
            parts.push(show(&self.pay_currency));
        }
        parts.retain(|part| !part.is_empty());
        format!("{}   (currencies never convert)", parts.join("   "))
    }

    /// Tabs, buttons, fields and picker rows on screen, for the test driver.
    pub fn button_boxes(&self) -> Vec<(String, [f32; 4])> {
        if !self.frame.open || self.frame.minimized {
            return Vec::new();
        }
        let place = |corner: [f32; 2], size: [f32; 2]| {
            let [x, y] = self.frame.at(corner);
            [x, y, size[0], size[1]]
        };
        let mut boxes: Vec<(String, [f32; 4])> = Vec::new();
        for (index, name) in TABS.iter().enumerate() {
            let (corner, size) = Self::tab_box(index);
            // Keep the old scenario names (ah_tab_browse, ah_tab_sell…)
            // beside the new section names.
            let old = ["browse", "sell", "orders", "mine", "claims", "history"][index];
            boxes.push((format!("ah_tab_{old}"), place(corner, size)));
            boxes.push((format!("ah_section_{}", name.to_lowercase().replace([' ', '/'], "_")), place(corner, size)));
        }
        for (index, (code, _)) in self.categories().iter().enumerate().take(9) {
            let (corner, size) = Self::category_box(index);
            boxes.push((format!("ah_category_{code}"), place(corner, size)));
        }
        let (corner, size) = Self::clear_filters_box();
        boxes.push(("ah_clear_filters".to_owned(), place(corner, size)));
        boxes.push(("ah_close".to_owned(), place([width() - 14.0, 3.0], [11.0, 11.0])));
        let (corner, refresh_w) = Self::refresh_box();
        boxes.push(("ah_refresh".to_owned(), place(corner, [refresh_w, SEARCH_H])));
        if self.primary_label().is_some() {
            let (corner, primary_w) = Self::primary_box();
            boxes.push(("ah_primary".to_owned(), place(corner, [primary_w, 20.0])));
        }
        if self.secondary_label().is_some() {
            let (corner, secondary_w) = if self.secondary_label() == Some("Search") { Self::search_box() } else { Self::secondary_box() };
            boxes.push(("ah_secondary".to_owned(), place(corner, [secondary_w, 20.0])));
        }
        for (field, _, corner, field_w) in self.fields() {
            boxes.push((format!("ah_field_{field:?}").to_lowercase(), place(corner, [field_w, FIELD_H])));
        }
        for (hit, corner, control_w, _) in self.controls() {
            let name = match hit {
                Hit::CurrencyPicker => "ah_currency_picker",
                Hit::FilterPicker => "ah_filter_picker",
                _ => "ah_sort",
            };
            boxes.push((name.to_owned(), place(corner, [control_w, CONTROL_H])));
            if hit == Hit::CurrencyPicker {
                // Older test-driver scenarios click the unit picker.
                boxes.push(("ah_unit_picker".to_owned(), place(corner, [control_w, CONTROL_H])));
            }
        }
        for (index, (_, corner, chip_w, _)) in self.chips().into_iter().enumerate() {
            boxes.push((format!("ah_chip_{index}"), place(corner, [chip_w, CONTROL_H])));
        }
        let view = self.view();
        for visible in 0..visible_rows().min(view.len().saturating_sub(self.scroll)) {
            let (corner, size) = Self::row_box(visible);
            boxes.push((format!("ah_row_{visible}"), place(corner, size)));
        }
        if self.picker.is_some() {
            for visible in 0..PICKER_VISIBLE.min(self.picker_entries().len().saturating_sub(self.picker_scroll)) {
                let (corner, size) = Self::picker_row_box(visible);
                boxes.push((format!("ah_picker_row_{visible}"), place(corner, size)));
            }
        }
        boxes
    }

    /// Detail / publish panel lines for the selected row (or the
    /// publish form), from the snapshot alone. Money lines always name
    /// their currency and never combine currencies; tax/net are local
    /// estimates — the server preview/answer is authoritative.
    pub fn detail_panel_lines(&self) -> Vec<String> {
        if !self.preview_lines.is_empty() {
            let mut lines = vec!["Server preview — check, then Confirm:".to_owned()];
            lines.extend(self.preview_lines.iter().cloned());
            return lines;
        }
        let Some(row) = self.selected_row() else {
            return match self.tab {
                Tab::Sell => vec![
                    "Publish a listing".to_owned(),
                    "Select an item from your inventory above, set quantity, currency and price each, then Publish.".to_owned(),
                    "The item moves into escrow; unsold items return as a claim after expiry.".to_owned(),
                ],
                Tab::Orders => vec![
                    "Buy Orders".to_owned(),
                    "Select an order to sell into it, or fill item ID, quantity, currency and price to create your own.".to_owned(),
                    "Creating an order escrows the full amount in its currency.".to_owned(),
                ],
                Tab::Browse => vec!["Select a listing to see its detail and buy it.".to_owned()],
                Tab::Mine => vec!["Select one of your listings to cancel it.".to_owned()],
                Tab::Claims => vec!["Select a claim, or Claim all. Claims pay out in their original currency.".to_owned()],
                Tab::History => vec!["Select a history entry. Amounts stay in their original currency.".to_owned()],
            };
        };
        let mut lines = vec![format!("{}  (item {})", row.label(), row.item_id)];
        let category =
            self.categories().into_iter().find(|(code, _)| code == row.category_code()).map_or_else(|| row.category_code().to_owned(), |(_, label)| label);
        let mut facts = vec![format!("Category: {category}")];
        if !row.subcategory.is_empty() {
            facts.push(row.subcategory.clone());
        }
        if row.refine > 0 {
            facts.push(format!("Refine +{}", row.refine));
        }
        facts.push(format!("Quantity: {}", group(row.amount)));
        if !row.extra.is_empty() {
            facts.push(row.extra.clone());
        }
        if !row.expires.is_empty() {
            facts.push(format!("Time left: {}", row.expires));
        }
        lines.push(facts.join("   ·   "));
        if row.price > 0 {
            let unit = row.price_label(&self.currencies);
            let qty = self.number(Field::Qty).unwrap_or(1).min(row.amount.max(1));
            let mut total_row = row.clone();
            total_row.price = row.price.saturating_mul(qty);
            lines.push(format!("Price each: {unit}    Total for {qty}: {}", total_row.price_label(&self.currencies)));
            if let Some(currency) = self.currency(&row.currency_code) {
                let balance = currency.balance.map_or_else(|| "unknown (open the currency picker)".to_owned(), group);
                lines.push(format!("Your {} balance: {balance}    Sale tax: {}% (seller)", currency.label, currency.tax_percent));
            }
        }
        if self.tab == Tab::Sell {
            if let (Some(qty), Some(price)) = (self.number(Field::Qty), self.number(Field::Price)) {
                let currency = self.pay_currency();
                let gross = qty.saturating_mul(price);
                let tax = gross.saturating_mul(u64::from(currency.tax_percent)) / 100;
                lines.push(format!(
                    "Publish estimate: {qty} x {} = {} gross, tax {} ({}%), net {} — server confirms.",
                    group(price),
                    group(gross),
                    group(tax),
                    currency.tax_percent,
                    group(gross.saturating_sub(tax))
                ));
            }
        }
        lines.extend(self.detail_lines.iter().cloned());
        lines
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
        // opaque footer strip over its bottom: no zone at another
        // opacity and no see-through strip under the status line.
        // Rail/detail separation is text accents and selection
        // highlights only, so the body stays one translucent layer.
        chrome.draw_body(layer, self.frame.position, [width(), height()]);

        // --- Left rail: sections ---
        for (index, name) in TABS.iter().enumerate() {
            let (corner, size) = Self::tab_box(index);
            let label = if *name == "Claims" && self.claims_badge > 0 { format!("Claims ({})", self.claims_badge) } else { (*name).to_owned() };
            let look = if index == self.tab.index() {
                2
            } else if contains(at(corner), size, pointer) {
                1
            } else {
                0
            };
            chrome.draw_text_button(layer, font, at(corner), size[0], &label, look);
        }

        // --- Left rail: categories ---
        let categories_title = if self.server_categories.is_empty() { "Categories (local grouping)" } else { "Categories" };
        layer.texts.push((categories_title.to_owned(), at([RAIL_X, CATEGORY_LABEL_Y]), NAVY));
        for (index, (code, label)) in self.categories().iter().enumerate().take(9) {
            let (corner, size) = Self::category_box(index);
            if *code == self.category {
                layer.sprites.push((&chrome.selection, at(corner), size));
            } else if contains(at(corner), size, pointer) {
                layer.sprites.push((&chrome.selection, at(corner), [size[0], 1.0]));
            }
            let color = if *code == self.category { NAVY } else { TEXT };
            layer.texts.push((Self::truncate(font, label, size[0] - 12.0), at([corner[0] + 8.0, corner[1] + 2.0]), color));
        }

        // --- Left rail: filters ---
        let fy = Self::filter_y();
        layer.texts.push(("Filters".to_owned(), at([RAIL_X, fy - 16.0]), NAVY));
        for (_, corner, control_w, label) in self.controls() {
            let look = usize::from(contains(at(corner), [control_w, CONTROL_H], pointer));
            chrome.draw_text_button(layer, font, at(corner), control_w, &Self::truncate(font, &label, control_w - 16.0), look);
        }
        // Price bounds only bite inside one currency; say so.
        let price_note = if matches!(self.filter, Filter::Currency(_)) { "Price in chosen currency:" } else { "Price (pick one currency):" };
        layer.texts.push((price_note.to_owned(), at([RAIL_X, fy + 46.0]), MUTED));
        let (corner, size) = Self::clear_filters_box();
        let look = usize::from(contains(at(corner), size, pointer));
        chrome.draw_text_button(layer, font, at(corner), size[0], "Clear all filters", look);

        // Balances at the rail's foot, earned vs cosmetic kept apart.
        let balances_y = height() - FOOTER - 80.0;
        layer.texts.push(("Balances".to_owned(), at([RAIL_X, balances_y]), NAVY));
        for (line, text) in self.balances_lines().iter().enumerate() {
            layer.texts.push((Self::truncate(font, text, RAIL_W), at([RAIL_X, balances_y + 16.0 + line as f32 * 15.0]), GOLD));
        }

        // --- Right: search row ---
        for (field, label, corner, field_w) in self.fields() {
            // Rail filter labels sit left of their boxes; the rest above.
            if matches!(field, Field::MinPrice | Field::MaxPrice | Field::RefineMin) {
                let label_x = if field == Field::MaxPrice { corner[0] - 28.0 } else { RAIL_X };
                layer.texts.push((label.clone(), at([label_x, corner[1] + 2.0]), MUTED));
            } else if field == Field::Search {
                layer.texts.push((Self::truncate(font, &label, field_w), at([corner[0], corner[1] - 14.0]), MUTED));
            } else {
                layer.texts.push((Self::truncate(font, &label, field_w + 30.0), at([corner[0], corner[1] - 14.0]), MUTED));
            }
            layer.sprites.push((&chrome.selection, at(corner), [field_w, FIELD_H]));
            let text = self.field_text(field);
            let shown = if self.focus == Some(field) { format!("{text}|") } else { text.to_owned() };
            layer.texts.push((Self::truncate(font, &shown, field_w - 6.0), at([corner[0] + 3.0, corner[1] + 2.0]), TEXT));
        }
        if self.secondary_label() == Some("Search") {
            let (corner, search_w) = Self::search_box();
            let look = usize::from(contains(at(corner), [search_w, SEARCH_H], pointer));
            chrome.draw_text_button(layer, font, at(corner), search_w, "Search", look);
        }
        let (corner, refresh_w) = Self::refresh_box();
        let look = usize::from(contains(at(corner), [refresh_w, SEARCH_H], pointer));
        chrome.draw_text_button(layer, font, at(corner), refresh_w, "Refresh", look);

        // Active-filter chips (click to drop one).
        for (_, corner, chip_w, label) in self.chips() {
            let look = usize::from(contains(at(corner), [chip_w, CONTROL_H], pointer));
            chrome.draw_text_button(layer, font, at(corner), chip_w, &Self::truncate(font, &label, chip_w - 12.0), look);
        }
        if self.chips().is_empty() {
            layer.texts.push((format!("{} — prices stay in their own currency, never converted", TABS[self.tab.index()]), at([RIGHT_X, CHIPS_Y + 3.0]), TEAL));
        }

        // --- Right: results table ---
        let columns = Self::columns();
        let headers = ["Item", "Qty", "Price each", "Total", "Seller / note", "Time left"];
        for (label, x) in headers.iter().zip(columns) {
            layer.texts.push(((*label).to_owned(), at([x, TABLE_HEAD_Y]), MUTED));
        }
        let view = self.view();
        let visible = visible_rows();
        match &self.phase {
            Phase::Loading => {
                layer.texts.push(("Loading...".to_owned(), at([RIGHT_X + 4.0, LIST_Y + 4.0]), TEAL));
            }
            Phase::Error(message) => {
                layer.texts.push((
                    Self::truncate(font, &format!("Something went wrong: {message}"), right_w() - 30.0),
                    at([RIGHT_X + 4.0, LIST_Y + 4.0]),
                    ERROR,
                ));
                layer.texts.push(("Press Refresh to try again, or Esc to close.".to_owned(), at([RIGHT_X + 4.0, LIST_Y + 22.0]), MUTED));
            }
            Phase::Ready if view.is_empty() => {
                let note = if self.rows.is_empty() {
                    match self.tab {
                        Tab::Browse => "No listings here yet. Empty search browses everything — try Clear all filters.",
                        Tab::Sell => "Nothing sellable in your inventory right now.",
                        Tab::Orders => "No buy orders here yet. Create one below.",
                        Tab::Mine => "You have no active listings.",
                        Tab::Claims => "No claims waiting.",
                        Tab::History => "No history yet.",
                    }
                    .to_owned()
                } else {
                    "Nothing matches these filters. Clear a chip or widen the price/refine bounds.".to_owned()
                };
                layer.texts.push((Self::truncate(font, &note, right_w() - 30.0), at([RIGHT_X + 4.0, LIST_Y + 4.0]), MUTED));
            }
            Phase::Ready => {}
        }
        for row_index in 0..visible {
            let Some(&index) = view.get(self.scroll + row_index) else { break };
            let row = &self.rows[index];
            let (corner, size) = Self::row_box(row_index);
            if self.selected == Some(index) {
                layer.sprites.push((&chrome.selection, at(corner), size));
            }
            let y = corner[1] + 3.0;
            let name = match row.kind.as_str() {
                "myorder" => format!("{} (Yours)", row.label()),
                "hist_buy" => format!("Bought {}", row.label()),
                "hist_sell" => format!("Sold {}", row.label()),
                _ => row.label(),
            };
            layer.texts.push((Self::truncate(font, &name, columns[1] - columns[0] - 8.0), at([columns[0], y]), TEXT));
            layer.texts.push((group(row.amount), at([columns[1], y]), TEXT));
            let price = row.price_label(&self.currencies);
            if !price.is_empty() {
                layer.texts.push((Self::truncate(font, &price, columns[3] - columns[2] - 8.0), at([columns[2], y]), GOLD));
                let mut total_row = row.clone();
                total_row.price = row.price.saturating_mul(row.amount.max(1));
                // Claims already carry their total in price.
                let total = if row.kind.starts_with("claim") { price.clone() } else { total_row.price_label(&self.currencies) };
                layer.texts.push((Self::truncate(font, &total, columns[4] - columns[3] - 8.0), at([columns[3], y]), TEXT));
            }
            layer.texts.push((Self::truncate(font, &row.extra, columns[5] - columns[4] - 8.0), at([columns[4], y]), MUTED));
            if !row.expires.is_empty() {
                layer.texts.push((Self::truncate(font, &row.expires, 72.0), at([columns[5], y]), MUTED));
            }
        }
        chrome.draw_text_button(layer, font, at([width() - 28.0, LIST_Y]), 20.0, "^", 0);
        chrome.draw_text_button(layer, font, at([width() - 28.0, LIST_Y + visible as f32 * ROW_H - 20.0]), 20.0, "v", 0);

        // --- Right: detail / publish panel ---
        let dy = detail_y();
        layer.sprites.push((&chrome.selection, at([RIGHT_X, dy]), [right_w(), 1.0]));
        layer.texts.push(("Detail".to_owned(), at([RIGHT_X, dy + 4.0]), NAVY));
        for (line, text) in self.detail_panel_lines().iter().take(5).enumerate() {
            layer.texts.push((Self::truncate(font, text, right_w() - 16.0), at([RIGHT_X + 8.0, dy + 22.0 + line as f32 * 16.0]), TEXT));
        }
        if let Some(label) = self.primary_label() {
            let (corner, primary_w) = Self::primary_box();
            let look = usize::from(contains(at(corner), [primary_w, 20.0], pointer));
            chrome.draw_text_button(layer, font, at(corner), primary_w, label, look);
        }
        if let Some(label) = self.secondary_label()
            && label != "Search"
        {
            let (corner, secondary_w) = Self::secondary_box();
            let look = usize::from(contains(at(corner), [secondary_w, 20.0], pointer));
            chrome.draw_text_button(layer, font, at(corner), secondary_w, label, look);
        }

        // The currency picker overlay: opaque backing (chrome.border is
        // near opaque), category + availability per entry, over the table.
        if self.picker.is_some() {
            let [picker_x, picker_y, picker_w, picker_h] = Self::picker_box();
            layer.sprites.push((&chrome.border, at([picker_x, picker_y]), [picker_w, picker_h]));
            let title = match self.picker {
                Some(PickerFor::Pay) => "Price in which currency? (no conversion)",
                _ => "Show rows priced in...",
            };
            layer.texts.push((title.to_owned(), at([picker_x + 6.0, picker_y + 3.0]), TEXT));
            let entries: Vec<String> = self.picker_entries().iter().map(|entry| self.picker_entry_label(entry)).collect();
            for visible in 0..PICKER_VISIBLE {
                let Some(entry) = entries.get(self.picker_scroll + visible) else { break };
                let (corner, size) = Self::picker_row_box(visible);
                if contains(at(corner), size, pointer) {
                    layer.sprites.push((&chrome.selection, at(corner), size));
                }
                let muted = entry.contains("not enabled yet");
                layer.texts.push((Self::truncate(font, entry, size[0] - 6.0), at([corner[0] + 3.0, corner[1] + 2.0]), if muted { MUTED } else { TEXT }));
            }
            chrome.draw_text_button(layer, font, at([picker_x + picker_w - 24.0, picker_y + 20.0]), 20.0, "^", 0);
            chrome.draw_text_button(layer, font, at([picker_x + picker_w - 24.0, picker_y + picker_h - 24.0]), 20.0, "v", 0);
        }

        // Opaque footer with the status line and row count.
        let [_, footer_y, _, _] = Self::footer_box();
        chrome.draw_footer(layer, at([0.0, height()]), width(), FOOTER);
        let status_color = if matches!(self.phase, Phase::Error(_)) { ERROR } else { TEXT };
        layer.texts.push((Self::truncate(font, &self.status, width() - 150.0), at([8.0, footer_y + 7.0]), status_color));
        let count = format!("{} of {} rows", view.len(), self.rows.len());
        layer.texts.push((count.clone(), at([width() - 8.0 - font.width(&count), footer_y + 7.0]), MUTED));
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
        assert_eq!(window.rows[0].currency_code, "zeny", "v1 rows without a currency tail are zeny");
        assert_eq!(window.rows[0].price_label(&window.currencies), "500z");
        assert_eq!(window.status, "Cheapest first.");
    }

    #[test]
    fn blank_search_browses_and_empty_snapshot_clears_rows() {
        let mut window = window_with(&["BEGIN\tbrowse\tok", "ROW\tlisting\t7\t909\tJellopy\t10\t500\tSeller\t0", "END"]);
        window.search = "   ".to_owned();
        assert_eq!(window.click(Hit::Secondary).as_deref(), Some("browse"), "blank Search is browse-all");
        window.focus = Some(Field::Search);
        window.search.clear();
        assert_eq!(window.enter().as_deref(), Some("browse"), "blank Enter is browse-all");
        window.apply_line("BEGIN\tbrowse\tGrouped by currency, cheapest first.");
        window.apply_line("END");
        assert!(window.frame.open && window.rows.is_empty() && window.selected.is_none());
        assert_eq!(window.click(Hit::Secondary).as_deref(), Some("browse"));
    }

    #[test]
    fn buy_intent_uses_selected_listing_and_qty() {
        let mut window = window_with(&["BEGIN\tbrowse\tok", "ROW\tlisting\t7\t909\tJellopy\t10\t500\tSeller\t0", "END"]);
        window.click(Hit::Row(0));
        window.qty = "3".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("buy\t7\t3"));
    }

    #[test]
    fn sell_and_order_intents_stay_v1_for_zeny() {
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

    /// The exact `currencies` answer shape the deployed server sends
    /// (S_WCurrencies): BEGIN currencies, then per catalogue row a
    /// ROW currency and a ROW balance.
    const CURRENCIES: [&str; 12] = [
        "BEGIN\tcurrencies\tCurrencies you can price in.",
        "ROW\tcurrency\tzeny\t0\tZeny\t1\t5\tzeny\t500000000",
        "ROW\tbalance\tzeny\t0\tZeny\t123456\t0\tzeny\t0",
        "ROW\tcurrency\tblacksmith_blessing\t6635\tBlacksmith Blessing\t1\t5\titem\t10000",
        "ROW\tbalance\tblacksmith_blessing\t6635\tBlacksmith Blessing\t9\t0\titem\t0",
        "ROW\tcurrency\tmora_coin\t6380\tMora Coin\t1\t5\titem\t100000",
        "ROW\tbalance\tmora_coin\t6380\tMora Coin\t42\t0\titem\t0",
        "ROW\tcurrency\tearned_credit\t0\tEarned Credits\t1\t5\tearned_credit\t1000000",
        "ROW\tbalance\tearned_credit\t0\tEarned Credits\t1200\t0\tearned_credit\t0",
        "ROW\tcurrency\tcosmetic_credit\t0\tCosmetic Credits\t1\t0\tcosmetic_credit\t1000000",
        "ROW\tbalance\tcosmetic_credit\t0\tCosmetic Credits\t7\t0\tcosmetic_credit\t0",
        "END",
    ];

    fn window_with_currencies(lines: &[&str]) -> Window {
        let mut window = window_with(lines);
        for line in CURRENCIES {
            window.apply_line(line);
        }
        window
    }

    #[test]
    fn currencies_snapshot_enables_balances_and_extends_the_catalogue() {
        let mut window = window_with(&["BEGIN\tsell\tok", "ROW\tinv\t5\t909\tJellopy\t10\t0\t\t0", "END"]);
        // Opening the picker asks for the snapshot and stays open.
        assert_eq!(window.click(Hit::CurrencyPicker).as_deref(), Some("currencies"));
        assert_eq!(window.picker, Some(PickerFor::Pay));
        for line in CURRENCIES {
            window.apply_line(line);
        }
        // A catalogue row the client did not ship with.
        window.apply_line("ROW\tcurrency\tnew_episode_token\t1000999\tNew Episode Token\t1\t5\titem\t100000");
        window.apply_line("ROW\tbalance\tnew_episode_token\t1000999\tNew Episode Token\t3\t0\titem\t0");
        assert!(window.currencies_loaded);
        assert_eq!(window.tab, Tab::Sell, "currencies snapshot keeps the tab");
        assert_eq!(window.rows.len(), 1, "currencies snapshot keeps the rows");
        assert_eq!(window.picker, Some(PickerFor::Pay), "currencies snapshot keeps the picker open");
        let mora = window.currency("mora_coin").unwrap();
        assert!(mora.enabled);
        assert_eq!(mora.balance, Some(42));
        assert_eq!(mora.tax_percent, 5);
        assert_eq!(mora.max_price, 100000);
        assert!(window.currency("new_episode_token").is_some(), "server can extend the catalogue without a client patch");
        assert!(window.currency("barter").unwrap().enabled, "answered snapshot enables barter_<item id>");
        assert!(!window.currency("gray_shard").unwrap().enabled, "not re-enabled by the snapshot = not accepted");
        assert!(window.balances_line().contains("Earned Credits: 1,200"));
        assert!(window.balances_line().contains("Cosmetic Credits: 7"));
        assert!(window.balances_line().contains("Blacksmith Blessing: 9"));

        // Pricing in an enabled item currency appends only its code.
        window.picker = None;
        window.pay_currency = "mora_coin".to_owned();
        window.click(Hit::Row(0));
        window.price = "3".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("list\t5\t10\t3\tmora_coin"));
    }

    #[test]
    fn unenabled_currencies_are_shown_but_never_sent_or_converted() {
        let mut window = window_with(&["BEGIN\tsell\tok", "ROW\tinv\t5\t909\tJellopy\t10\t0\t\t0", "END"]);
        assert!(window.balances_line().contains("Earned Credits: —"), "unknown balance is never a guessed zero");
        for code in ["blacksmith_blessing", "earned_credit", "cosmetic_credit", "barter", "gray_shard"] {
            window.pay_currency = code.to_owned();
            window.click(Hit::Row(0));
            window.price = "2".to_owned();
            window.pay_item = "909".to_owned();
            assert_eq!(window.click(Hit::Primary), None, "{code} must not be sent before the server enables it");
            assert!(window.status.contains("not enabled by the server yet"), "{}", window.status);
        }
        // A currency the snapshot disables stays refused afterwards.
        let mut window = window_with_currencies(&["BEGIN\tsell\tok", "ROW\tinv\t5\t909\tJellopy\t10\t0\t\t0", "END"]);
        window.apply_line("ROW\tcurrency\tmora_coin\t6380\tMora Coin\t0\t5\titem\t100000");
        window.pay_currency = "mora_coin".to_owned();
        window.click(Hit::Row(0));
        window.price = "2".to_owned();
        assert_eq!(window.click(Hit::Primary), None);
        assert!(window.status.contains("not enabled by the server yet"), "{}", window.status);
    }

    #[test]
    fn barter_blessing_and_credit_intents_when_enabled() {
        let mut window = window_with_currencies(&["BEGIN\torders\tok", "END"]);
        window.pay_currency = "barter".to_owned();
        window.item = "4001".to_owned();
        window.qty = "1".to_owned();
        window.price = "2".to_owned();
        assert_eq!(window.click(Hit::Primary), None, "barter without a pay item is refused locally");
        window.pay_item = "12103".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("order_create\t4001\t1\t2\tbarter_12103"));

        window.pay_currency = "blacksmith_blessing".to_owned();
        window.price = "4".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("order_create\t4001\t1\t4\tblacksmith_blessing"));
        // Over the server max price for Blessings: refused locally.
        window.price = "10001".to_owned();
        assert_eq!(window.click(Hit::Primary), None);
        assert!(window.status.contains("maximum"), "{}", window.status);

        window.pay_currency = "earned_credit".to_owned();
        window.price = "50".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("order_create\t4001\t1\t50\tearned_credit"));
        window.pay_currency = "cosmetic_credit".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("order_create\t4001\t1\t50\tcosmetic_credit"));
    }

    #[test]
    fn rows_name_their_currency_and_filter_and_sort_stay_honest() {
        let mut window = window_with(&[
            "BEGIN\tbrowse\tGrouped by currency, cheapest first.",
            "ROW\tlisting\t1\t909\tJellopy\t10\t500\tA\t0\tzeny\t0",
            "ROW\tlisting\t2\t909\tJellopy\t10\t3\tB\t0\tmora_coin\t6380",
            "ROW\tlisting\t3\t909\tJellopy\t10\t100\tC\t0\tzeny\t0",
            "ROW\tlisting\t4\t909\tJellopy\t10\t1\tD\t0\tmora_coin\t6380",
            "ROW\tlisting\t5\t909\tJellopy\t10\t2\tE\t0\tblacksmith_blessing\t6635",
            "ROW\tlisting\t6\t909\tJellopy\t10\t2\tF\t0\tbarter_12103\t12103",
            "ROW\tclaim_currency\t7\t6635\tBlacksmith Blessing\t1\t9\tSale\t0\tblacksmith_blessing\t6635",
            "END",
        ]);
        assert_eq!(window.rows[1].price_label(&window.currencies), "3 x Mora Coin");
        assert_eq!(window.rows[4].price_label(&window.currencies), "2 x Blacksmith Blessing");
        assert_eq!(window.rows[5].price_label(&window.currencies), "2 x item 12103");

        // Price sort groups by currency; 1 Mora Coin never outranks 100z.
        window.sort = Sort::PriceLow;
        let ids: Vec<u64> = window.view().iter().map(|&index| window.rows[index].id).collect();
        assert_eq!(ids, vec![3, 1, 4, 2, 5, 7, 6]);

        window.filter = Filter::Category("item".to_owned());
        let ids: Vec<u64> = window.view().iter().map(|&index| window.rows[index].id).collect();
        assert_eq!(ids, vec![4, 2, 5, 7]);
        window.filter = Filter::Category("barter".to_owned());
        assert_eq!(window.view().len(), 1);
        window.filter = Filter::Currency("barter_12103".to_owned());
        assert_eq!(window.view().len(), 1);
        window.filter = Filter::Currency("blacksmith_blessing".to_owned());
        assert_eq!(window.view().len(), 2);
    }

    #[test]
    fn picker_chooses_pay_currency_and_filter() {
        let mut window = window_with_currencies(&["BEGIN\tsell\tok", "END"]);
        assert_eq!(window.click(Hit::CurrencyPicker).as_deref(), Some("currencies"), "opening the picker refreshes the catalogue");
        assert_eq!(window.picker, Some(PickerFor::Pay));
        let blessing = window.currencies.iter().position(|currency| currency.code == "blacksmith_blessing").unwrap();
        window.click(Hit::PickerRow(blessing));
        assert_eq!(window.pay_currency, "blacksmith_blessing");
        assert!(window.status.contains("Sale tax 5%"), "{}", window.status);

        window.click(Hit::Tab(0));
        assert_eq!(window.click(Hit::FilterPicker).as_deref(), Some("currencies"));
        // Entries: All, then kinds present (zeny, item, barter,
        // earned, cosmetic), then one per currency.
        window.click(Hit::PickerRow(2));
        assert_eq!(window.filter, Filter::Category("item".to_owned()));
        // Closing the picker sends nothing.
        window.click(Hit::FilterPicker);
        assert_eq!(window.click(Hit::FilterPicker), None);
        assert_eq!(window.picker, None);
    }

    #[test]
    fn footer_and_picker_cover_their_boxes() {
        // Friheim footer rule: the opaque strip spans the full width and
        // reaches the window's bottom edge, over the 40% body.
        assert_eq!(Window::footer_box(), [0.0, height() - FOOTER, width(), FOOTER]);
        assert!(width() >= 880.0 && height() >= 620.0, "full-screen on the classic canvas");
        assert!(LIST_Y + visible_rows() as f32 * ROW_H <= detail_y(), "table clears the detail panel");
        assert!(detail_y() + DETAIL_H <= height() - FOOTER, "detail panel clears the footer");
        let [x, y, picker_w, picker_h] = Window::picker_box();
        assert!(x >= RIGHT_X && x + picker_w <= width() && y + picker_h <= detail_y(), "picker stays over the table, clear of detail/footer");
        let (height, width) = (picker_h, picker_w);
        assert!(y + 20.0 + PICKER_VISIBLE as f32 * ROW_H <= y + height);
    }

    #[test]
    fn categories_filter_locally_and_server_metadata_wins() {
        let mut window = window_with(&[
            "BEGIN\tbrowse\tok",
            "ROW\tlisting\t1\t4001\tPoring Card\t1\t900000\tA\t0\tzeny\t0",
            "ROW\tlisting\t2\t1201\tKnife\t1\t50\tB\t7\tzeny\t0",
            "ROW\tlisting\t3\t501\tRed Potion\t10\t60\tC\t0\tzeny\t0",
            "ROW\tlisting\t4\t909\tJellopy\t10\t500\tD\t0\tzeny\t0\tmaterials\tetc\t6d 4h",
            "END",
        ]);
        assert_eq!(window.phase, Phase::Ready);
        window.click(Hit::Category(3)); // Cards
        assert_eq!(window.view().len(), 1);
        assert_eq!(window.rows[window.view()[0]].name, "Poring Card");
        window.click(Hit::Category(6)); // Materials / Etc. (server tail)
        assert_eq!(window.view().len(), 1);
        assert_eq!(window.rows[window.view()[0]].expires, "6d 4h");
        window.click(Hit::ClearFilters);
        assert_eq!(window.category, "all");
        assert_eq!(window.view().len(), 4);
        // Server categories replace the built-ins.
        for line in ["BEGIN\tcategories", "ROW\tcategory\tall\tAll Items\t4", "ROW\tcategory\tcards\tCards\t1", "END"] {
            window.apply_line(line);
        }
        assert_eq!(window.categories().len(), 2);
        assert_eq!(window.categories()[1].1, "Cards (1)");
        assert!(window.frame.open, "metadata never reopens/closes the window");
    }

    #[test]
    fn price_bounds_only_inside_one_currency_and_refine_filter() {
        let mut window = window_with(&[
            "BEGIN\tbrowse\tok",
            "ROW\tlisting\t1\t909\tJellopy\t10\t500\tA\t0\tzeny\t0",
            "ROW\tlisting\t2\t909\tJellopy\t10\t3\tB\t9\tmora_coin\t6380",
            "END",
        ]);
        window.min_price = "100".to_owned();
        assert_eq!(window.view().len(), 2, "bounds ignored across currencies: no fake comparison");
        window.filter = Filter::Currency("zeny".to_owned());
        assert_eq!(window.view().len(), 1);
        window.filter = Filter::All;
        window.min_price.clear();
        window.refine_min = "7".to_owned();
        assert_eq!(window.view().len(), 1);
        assert_eq!(window.rows[window.view()[0]].refine, 9);
    }

    #[test]
    fn loading_error_and_empty_states() {
        let mut window = window_with(&["BEGIN\tbrowse\tok", "END"]);
        assert_eq!(window.phase, Phase::Ready);
        assert!(window.view().is_empty(), "empty browse is a state, not a crash");
        let intent = window.click(Hit::Refresh);
        assert_eq!(intent.as_deref(), Some("browse"));
        assert_eq!(window.phase, Phase::Loading);
        window.apply_line("BEGIN\terror\tListing already sold.");
        assert_eq!(window.phase, Phase::Error("Listing already sold.".to_owned()));
        assert!(window.escape() == false, "nothing local to undo: caller closes via Esc order");
        window.focus = Some(Field::Search);
        assert!(window.escape() && window.focus.is_none(), "Esc drops focus first");
    }

    #[test]
    fn capabilities_gate_detail_search_and_preview_with_v1_fallback() {
        // No capabilities: selection sends nothing, buy is v1 direct.
        let mut window = window_with(&["BEGIN\tbrowse\tok", "ROW\tlisting\t7\t909\tJellopy\t10\t500\tSeller\t0", "END"]);
        assert_eq!(window.click(Hit::Row(0)), None);
        window.qty = "2".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("buy\t7\t2"));

        // With capabilities: detail on select, preview before buy,
        // server search carries category/currency/sort.
        let mut window = window_with(&["BEGIN\tbrowse\tok", "ROW\tlisting\t7\t909\tJellopy\t10\t500\tSeller\t0", "END"]);
        for line in ["BEGIN\tcapabilities", "ROW\tcapability\tdetail", "ROW\tcapability\tpreview", "ROW\tcapability\tsearch", "END"] {
            window.apply_line(line);
        }
        assert_eq!(window.click(Hit::Row(0)).as_deref(), Some("detail\t7"));
        window.apply_line("BEGIN\tdetail");
        window.apply_line("ROW\tdetail\tA squishy classic.");
        window.apply_line("END");
        assert!(window.detail_panel_lines().iter().any(|line| line.contains("squishy")));
        window.qty = "2".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("buy_preview\t7\t2"), "preview first, action not sent yet");
        window.apply_line("BEGIN\tpreview\tCheck the preview.");
        window.apply_line("ROW\tdetail\tTotal: 1,000z");
        window.apply_line("END");
        assert_eq!(window.primary_label(), Some("Confirm"));
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("buy\t7\t2"), "confirm sends the original action once");
        window.search = "jell".to_owned();
        window.category = "materials".to_owned();
        assert_eq!(window.load_intent(), "browse\tjell\tmaterials\tall\tserver");
        window.search.clear();
        assert_eq!(window.load_intent(), "browse\t\tmaterials\tall\tserver", "blank search still browses");
    }

    #[test]
    fn detail_panel_names_currency_and_estimates_publish() {
        let mut window = window_with_currencies(&["BEGIN\tsell\tok", "ROW\tinv\t5\t4001\tPoring Card\t1\t0\t\t0", "END"]);
        window.click(Hit::Row(0));
        window.price = "1000".to_owned();
        let lines = window.detail_panel_lines().join("\n");
        assert!(lines.contains("Poring Card"), "{lines}");
        assert!(lines.contains("Category: Cards"), "{lines}");
        assert!(lines.contains("net 950"), "{lines}");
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
