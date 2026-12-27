//! The Friheim Auction House window: Browse/Search, Sell, Buy Orders,
//! Mine, Claims and History in one graphical window.
//!
//! Protocol v1/v2 (private packets CZ 0x0F01 / ZC 0x0F02): the window
//! only sends tab-separated intents; the server re-validates items,
//! payment, escrow, fees and limits and answers with BEGIN/ROW/END data
//! lines. Nothing Auction House reaches the chat window. The server is
//! authoritative: a row here is a snapshot, never a promise, and every
//! action's reply is a fresh snapshot with a status line.
//!
//! Multiple payment units (v2, backwards compatible — see
//! `docs/auction-house-units.md` in friheim-market-ui for the contract):
//! a listing/order/claim is priced in ONE unit: zeny, an episode coin or
//! token, another valuable item (Blessings included), a barter item the
//! seller names, credits earned through gameplay, or cosmetic credits
//! (kept separate, cosmetics only). Units are never converted into each
//! other here: there is no exchange rate, no combined total, and price
//! sorting groups by unit before comparing amounts within that unit.
//! The server advertises the units it actually accepts with `UNIT`
//! lines; until it does, only zeny can be sent (the v1 intents, byte for
//! byte) and every other unit is shown but refused locally with an
//! honest status instead of silently falling back to zeny.

use rustnarok_client::text::Font;

use crate::shop::group;
use crate::window::{Chrome, Frame, TITLE_HEIGHT, TitleHit};
use crate::{Layer, contains, screen};

pub const WIDTH: f32 = 640.0;
pub const HEIGHT: f32 = 456.0;
/// The opaque footer strip (status line) along the bottom.
const FOOTER: f32 = 29.0;
const TABS: [&str; 6] = ["Browse", "Sell", "Buy Orders", "Mine", "Claims", "History"];
const TAB_VERBS: [&str; 6] = ["browse", "sell", "orders", "mine", "claims", "history"];
const TAB_Y: f32 = TITLE_HEIGHT + 4.0;
const TAB_H: f32 = 20.0;
const FIELD_Y: f32 = TAB_Y + TAB_H + 16.0;
const FIELD_H: f32 = 18.0;
/// The unit/filter/sort control row under the fields.
const CONTROL_Y: f32 = FIELD_Y + FIELD_H + 8.0;
const CONTROL_H: f32 = 20.0;
const LIST_Y: f32 = CONTROL_Y + CONTROL_H + 18.0;
const ROW_H: f32 = 18.0;
const VISIBLE: usize = 14;
const TEXT: [u8; 3] = [0, 0, 0];
const MUTED: [u8; 3] = [0x55, 0x55, 0x55];
/// The unit picker overlay: an opaque box over the list.
const PICKER: [f32; 4] = [8.0, CONTROL_Y + CONTROL_H + 2.0, 392.0, 224.0];
const PICKER_VISIBLE: usize = 11;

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

/// One payment unit the window can price in. The catalogue is extensible:
/// the built-in entries below are the display fallback, and the server
/// adds, renames, enables and balances units with `UNIT` lines (see the
/// contract doc). `enabled` means the server advertised it as accepted;
/// only zeny starts enabled, matching the v1 server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub id: String,
    pub label: String,
    /// currency | episode | valuable | barter | earned | cosmetic
    pub category: String,
    /// Backing item for item-backed units (episode coins, Blessings, …);
    /// 0 for zeny/credits and for generic barter (seller names the item).
    pub item_id: u32,
    /// The player's balance as last sent by the server; `None` = unknown,
    /// shown as "—", never guessed.
    pub balance: Option<u64>,
    pub enabled: bool,
}

impl Unit {
    fn builtin(id: &str, label: &str, category: &str, item_id: u32) -> Self {
        Self { id: id.to_owned(), label: label.to_owned(), category: category.to_owned(), item_id, balance: None, enabled: id == "zeny" }
    }

    fn category_label(&self) -> &'static str {
        match self.category.as_str() {
            "currency" => "Currency",
            "episode" => "Episode coin/token",
            "valuable" => "Valuable",
            "barter" => "Barter item",
            "earned" => "Earned credits",
            "cosmetic" => "Cosmetic credits",
            _ => "Unit",
        }
    }

    /// Picker line: category, name, backing item and honest availability.
    fn picker_label(&self) -> String {
        let mut label = format!("[{}] {}", self.category_label(), self.label);
        if self.item_id > 0 {
            label.push_str(&format!(" (item {})", self.item_id));
        }
        if let Some(balance) = self.balance {
            label.push_str(&format!(" — you have {}", group(balance)));
        }
        if !self.enabled {
            label.push_str(" — not enabled yet");
        }
        label
    }
}

/// The built-in catalogue. Item IDs are the renewal item DB's (checked
/// against friheim-server `db/re/item_db_etc.yml`); the server's `UNIT`
/// lines override label/category/item/balance and decide what is really
/// accepted, so this list can grow server-side without a client patch.
pub fn builtin_units() -> Vec<Unit> {
    [
        // Money and Friheim's own units. Earned credits come from playing
        // (never bought, no pay-to-win); cosmetic credits are separate
        // and only ever price cosmetics — the server enforces both.
        ("zeny", "Zeny", "currency", 0),
        ("credits_earned", "Credits (earned in game)", "earned", 0),
        ("credits_cosmetic", "Cosmetic Credits", "cosmetic", 0),
        ("blessings", "Blessings", "valuable", 6635), // Blacksmith Blessing
        ("barter", "Barter (name an item)", "barter", 0),
        // Episode / instance coins and tokens.
        ("manuk_coin", "Manuk Coin", "episode", 6080),
        ("splendide_coin", "Splendide Coin", "episode", 6081),
        ("mora_coin", "Mora Coin", "episode", 6380),
        ("eden_merit_badge", "Eden Merit Badge", "episode", 6495),
        ("temporal_crystal", "Temporal Crystal", "episode", 6607),
        ("coagulated_spell", "Coagulated Spell", "episode", 6608),
        ("geffen_coin", "Geffen Coin (Magic Tournament)", "episode", 6671),
        ("gray_shard", "Gray Shard", "episode", 6672),
        ("honor_token", "Honor Token", "episode", 6919),
        ("charleston_parts", "Charleston Parts", "episode", 6752),
        ("schwarz_honor_token", "Schwarz's Honor Token", "episode", 25155),
        ("illusion_stone", "Illusion Stone", "episode", 25271),
        ("amethyst_fragment", "Amethyst Fragment", "episode", 1000405),
        ("snow_flower", "Snow Flower", "episode", 1000608),
        // Other valuables players already trade in.
        ("mithril_coin", "Mithril Coin", "valuable", 674),
        ("platinum_coin", "Platinum Coin", "valuable", 677),
        ("gold_coin", "Gold Coin", "valuable", 671),
        ("dead_branch", "Dead Branch", "valuable", 604),
        ("old_card_album", "Old Card Album", "valuable", 616),
        ("bloody_branch", "Bloody Branch", "valuable", 12103),
        ("valor_badge", "Valor Badge", "valuable", 7829),
        ("bravery_badge", "Bravery Badge", "valuable", 7828),
        ("kvm_badge", "KVM Badge", "valuable", 6376),
        ("war_badge", "War Badge", "valuable", 7773),
        ("siege_guild_coin", "Siege Guild Coin", "valuable", 6615),
        ("endless_tower_coin", "Endless Tower Coin", "valuable", 6368),
        ("arena_coin", "Arena Coin", "valuable", 6365),
        ("gvg_coin", "GvG Coin", "valuable", 6364),
    ]
    .into_iter()
    .map(|(id, label, category, item_id)| Unit::builtin(id, label, category, item_id))
    .collect()
}

/// One server row: `ROW kind id item_id name amount price extra refine`
/// plus the v2 tail `unit_id pay_item_id pay_name` (absent = zeny).
/// `price` is per unit of the listed item, in `unit_id` units; for
/// claims it is the total proceeds in that unit.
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
    pub unit_id: String,
    pub pay_item_id: u32,
    pub pay_name: String,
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
            unit_id: fields.get(9).filter(|unit| !unit.is_empty()).map_or_else(|| "zeny".to_owned(), |unit| (*unit).to_owned()),
            pay_item_id: fields.get(10).and_then(|item| item.parse().ok()).unwrap_or(0),
            pay_name: fields.get(11).map_or_else(String::new, |name| (*name).to_owned()),
        })
    }

    fn label(&self) -> String {
        if self.refine > 0 { format!("+{} {}", self.refine, self.name) } else { self.name.clone() }
    }

    /// "500z", "3 x Mora Coin", "2 x Blessings", "10 Credits (earned in
    /// game)", "2 x <barter item>". The unit is always named — a bare
    /// number would imply zeny and invite a conversion that does not exist.
    fn price_label(&self, units: &[Unit]) -> String {
        if self.price == 0 {
            return String::new();
        }
        if self.unit_id == "zeny" {
            return format!("{}z", group(self.price));
        }
        let name = if !self.pay_name.is_empty() {
            self.pay_name.clone()
        } else {
            match self.unit_id.as_str() {
                // Short forms that fit the price column; the picker and
                // balances line carry the full names.
                "credits_earned" => "Credits (earned)".to_owned(),
                "credits_cosmetic" => "Cosmetic Credits".to_owned(),
                _ => units.iter().find(|unit| unit.id == self.unit_id).map_or_else(|| self.unit_id.clone(), |unit| unit.label.clone()),
            }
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
}

/// Which list the unit picker is choosing for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickerFor {
    /// The unit a new listing / buy order is priced in (Sell, Orders).
    Pay,
    /// The Browse/Mine/Claims/History row filter.
    Filter,
}

/// Row filter: everything, one category, or one unit.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Filter {
    All,
    Category(String),
    Unit(String),
}

impl Filter {
    fn label(&self, units: &[Unit]) -> String {
        match self {
            Filter::All => "All units".to_owned(),
            Filter::Category(category) => format!("{}s", Unit::builtin("", "", category, 0).category_label()),
            Filter::Unit(id) => units.iter().find(|unit| &unit.id == id).map_or_else(|| id.clone(), |unit| unit.label.clone()),
        }
    }

    fn accepts(&self, row: &Row, units: &[Unit]) -> bool {
        match self {
            Filter::All => true,
            Filter::Unit(id) => &row.unit_id == id,
            Filter::Category(category) => units.iter().find(|unit| unit.id == row.unit_id).is_some_and(|unit| &unit.category == category),
        }
    }
}

/// Honest sorts only: price compares amounts inside one unit, grouped by
/// unit — never across units, because no exchange rate exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Server,
    PriceLow,
    PriceHigh,
    Name,
}

impl Sort {
    fn next(self) -> Self {
        match self {
            Sort::Server => Sort::PriceLow,
            Sort::PriceLow => Sort::PriceHigh,
            Sort::PriceHigh => Sort::Name,
            Sort::Name => Sort::Server,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Sort::Server => "Sort: server order",
            Sort::PriceLow => "Sort: price low-high (per unit)",
            Sort::PriceHigh => "Sort: price high-low (per unit)",
            Sort::Name => "Sort: name",
        }
    }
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
    UnitPicker,
    FilterPicker,
    SortCycle,
    PickerRow(usize),
    PickerUp,
    PickerDown,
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
    /// Barter only: the item ID the seller/buyer asks to be paid in.
    pub pay_item: String,
    /// The extensible unit catalogue (built-ins + server `UNIT` lines).
    pub units: Vec<Unit>,
    /// Unit chosen for a new listing / buy order.
    pub pay_unit: String,
    filter: Filter,
    sort: Sort,
    picker: Option<PickerFor>,
    picker_scroll: usize,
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
            pay_item: String::new(),
            units: builtin_units(),
            pay_unit: "zeny".to_owned(),
            filter: Filter::All,
            sort: Sort::Server,
            picker: None,
            picker_scroll: 0,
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

    /// The picker overlay's box: opaque backing over the list, inside the
    /// window and clear of the footer.
    pub fn picker_box() -> [f32; 4] {
        PICKER
    }

    fn unit(&self, id: &str) -> Option<&Unit> {
        self.units.iter().find(|unit| unit.id == id)
    }

    fn pay_unit(&self) -> &Unit {
        // The catalogue always holds zeny; a vanished choice falls back to
        // it for display, and `payment_tail` still refuses to send anything else.
        self.unit(&self.pay_unit).unwrap_or(&self.units[0])
    }

    /// One ZC data line. BEGIN opens the window on that tab with a fresh
    /// snapshot; UNIT upserts one catalogue unit (the server's word on
    /// label, category, backing item, balance and acceptance); ROW
    /// appends; END is a no-op marker. The catalogue survives BEGIN, so
    /// the server may send UNIT lines once per snapshot or only on change.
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
                self.picker = None;
                self.frame.open = true;
                self.frame.minimized = false;
            }
            Some("UNIT") if fields.len() >= 5 => {
                // UNIT id category label item_id [balance|-1] [enabled 0|1]
                let id = fields[1].trim();
                if id.is_empty() || id.len() > 48 {
                    return;
                }
                let balance = fields.get(5).and_then(|value| value.parse::<i64>().ok()).filter(|value| *value >= 0).map(|value| value as u64);
                let enabled = fields.get(6).is_none_or(|value| *value != "0");
                let unit = Unit {
                    id: id.to_owned(),
                    category: fields[2].trim().to_owned(),
                    label: fields[3].chars().take(48).collect(),
                    item_id: fields[4].parse().unwrap_or(0),
                    balance,
                    enabled,
                };
                match self.units.iter_mut().find(|known| known.id == unit.id) {
                    Some(known) => *known = unit,
                    None => self.units.push(unit),
                }
            }
            Some("ROW") => {
                if let Some(row) = Row::parse(&fields) {
                    // A row priced in a unit the catalogue does not know
                    // yet still renders honestly: register it as a
                    // server-offered unit under its own id/pay name.
                    if self.unit(&row.unit_id).is_none() {
                        self.units.push(Unit {
                            id: row.unit_id.clone(),
                            label: if row.pay_name.is_empty() { row.unit_id.clone() } else { row.pay_name.clone() },
                            category: if row.pay_item_id > 0 { "barter".to_owned() } else { "valuable".to_owned() },
                            item_id: row.pay_item_id,
                            balance: None,
                            enabled: true,
                        });
                    }
                    self.rows.push(row);
                }
            }
            _ => {}
        }
    }

    /// Row indices as shown: filter, then the honest sort. Price sorts
    /// group by unit (first-seen group order) and compare only inside a
    /// group; rows without a price sink to their group's end.
    fn view(&self) -> Vec<usize> {
        let mut view: Vec<usize> = (0..self.rows.len()).filter(|&index| self.filter.accepts(&self.rows[index], &self.units)).collect();
        match self.sort {
            Sort::Server => {}
            Sort::Name => view.sort_by(|&a, &b| self.rows[a].name.to_lowercase().cmp(&self.rows[b].name.to_lowercase()).then(a.cmp(&b))),
            Sort::PriceLow | Sort::PriceHigh => {
                let mut groups: Vec<&str> = Vec::new();
                for &index in &view {
                    if !groups.contains(&self.rows[index].unit_id.as_str()) {
                        groups.push(&self.rows[index].unit_id);
                    }
                }
                let rank = |index: usize| groups.iter().position(|unit| *unit == self.rows[index].unit_id).unwrap_or(usize::MAX);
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
        let unit = self.pay_unit();
        match unit.id.as_str() {
            "zeny" => "Price each (z)".to_owned(),
            "barter" => "Barter qty each".to_owned(),
            _ => format!("Qty each ({})", unit.label),
        }
    }

    fn fields(&self) -> Vec<(Field, String, [f32; 2], f32)> {
        // (field, label, corner, width); labels sit above the boxes.
        let barter = self.pay_unit == "barter";
        match self.tab {
            Tab::Browse => {
                vec![(Field::Search, "Search name or item ID".to_owned(), [8.0, FIELD_Y], 300.0), (Field::Qty, "Qty".to_owned(), [316.0, FIELD_Y], 64.0)]
            }
            Tab::Sell => {
                let mut fields = vec![(Field::Qty, "Qty".to_owned(), [8.0, FIELD_Y], 64.0), (Field::Price, self.price_field_label(), [80.0, FIELD_Y], 150.0)];
                if barter {
                    fields.push((Field::PayItem, "Paid in item ID".to_owned(), [238.0, FIELD_Y], 110.0));
                }
                fields
            }
            Tab::Orders => {
                let mut fields = vec![
                    (Field::Item, "Item ID (new order)".to_owned(), [8.0, FIELD_Y], 110.0),
                    (Field::Qty, "Qty".to_owned(), [126.0, FIELD_Y], 54.0),
                    (Field::Price, self.price_field_label(), [188.0, FIELD_Y], 110.0),
                ];
                if barter {
                    fields.push((Field::PayItem, "Paid in item ID".to_owned(), [306.0, FIELD_Y], 76.0));
                }
                fields
            }
            _ => vec![],
        }
    }

    fn field_text(&self, field: Field) -> &str {
        match field {
            Field::Search => &self.search,
            Field::Item => &self.item,
            Field::Qty => &self.qty,
            Field::Price => &self.price,
            Field::PayItem => &self.pay_item,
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

    /// Control-row buttons: (hit, corner, width, label). Sell/Orders pick
    /// the payment unit for what they create; the other tabs filter rows.
    /// Sort is everywhere rows are listed.
    fn controls(&self) -> Vec<(Hit, [f32; 2], f32, String)> {
        let unit = self.pay_unit();
        let picker = match self.tab {
            Tab::Sell | Tab::Orders => {
                (Hit::UnitPicker, format!("Paid in: {} [{}]{}", unit.label, unit.category_label(), if unit.enabled { "" } else { " (not enabled yet)" }))
            }
            _ => (Hit::FilterPicker, format!("Unit filter: {}", self.filter.label(&self.units))),
        };
        vec![(picker.0, [8.0, CONTROL_Y], 380.0, picker.1), (Hit::SortCycle, [396.0, CONTROL_Y], 236.0, self.sort.label().to_owned())]
    }

    fn row_box(visible: usize) -> ([f32; 2], [f32; 2]) {
        ([8.0, LIST_Y + visible as f32 * ROW_H], [WIDTH - 40.0, ROW_H])
    }

    /// Picker entries as (label, action index): for Pay, one per unit;
    /// for Filter, All + each category present + one per unit.
    fn picker_entries(&self) -> Vec<String> {
        match self.picker {
            Some(PickerFor::Pay) => self.units.iter().map(Unit::picker_label).collect(),
            Some(PickerFor::Filter) => {
                let mut entries = vec!["All units".to_owned()];
                for category in ["currency", "episode", "valuable", "barter", "earned", "cosmetic"] {
                    if self.units.iter().any(|unit| unit.category == category) {
                        entries.push(format!("All {}s", Unit::builtin("", "", category, 0).category_label()));
                    }
                }
                entries.extend(self.units.iter().map(Unit::picker_label));
                entries
            }
            None => Vec::new(),
        }
    }

    fn picker_row_box(visible: usize) -> ([f32; 2], [f32; 2]) {
        ([PICKER[0] + 4.0, PICKER[1] + 20.0 + visible as f32 * ROW_H], [PICKER[2] - 28.0, ROW_H])
    }

    pub fn hit(&self, cursor: [f32; 2]) -> Option<Hit> {
        let local = self.frame.local(cursor, HEIGHT)?;
        if let Some(hit) = self.frame.title_hit(local) {
            return Some(Hit::Title(hit));
        }
        if self.frame.minimized {
            return Some(Hit::Window);
        }
        // The picker overlay takes clicks first while it is open.
        if self.picker.is_some() {
            if contains([PICKER[0] + PICKER[2] - 24.0, PICKER[1] + 20.0], [20.0, 20.0], local) {
                return Some(Hit::PickerUp);
            }
            if contains([PICKER[0] + PICKER[2] - 24.0, PICKER[1] + PICKER[3] - 24.0], [20.0, 20.0], local) {
                return Some(Hit::PickerDown);
            }
            for visible in 0..PICKER_VISIBLE {
                let (corner, size) = Self::picker_row_box(visible);
                if contains(corner, size, local) {
                    return Some(Hit::PickerRow(visible));
                }
            }
            if contains([PICKER[0], PICKER[1]], [PICKER[2], PICKER[3]], local) {
                return Some(Hit::Window);
            }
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
        for (hit, corner, width, _) in self.controls() {
            if contains(corner, [width, CONTROL_H], local) {
                return Some(hit);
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

    /// The v2 payment tail for a create intent, or a local refusal.
    /// Zeny keeps the exact v1 intent (empty tail). Any other unit is
    /// only sent once the server advertised it with a UNIT line — never
    /// silently priced in zeny instead.
    fn payment_tail(&mut self) -> Option<String> {
        let unit = self.pay_unit().clone();
        if unit.id == "zeny" {
            return Some(String::new());
        }
        if !unit.enabled {
            self.status = format!("{} is not enabled by the server yet, so nothing was sent. Pick Zeny or wait for the server to enable it.", unit.label);
            return None;
        }
        let pay_item = if unit.id == "barter" {
            match self.number(Field::PayItem) {
                Some(item) => item,
                None => {
                    self.status = "Barter needs the item ID you want to be paid in.".to_owned();
                    return None;
                }
            }
        } else {
            u64::from(unit.item_id)
        };
        Some(format!("\t{}\t{pay_item}", unit.id))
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
            Tab::Sell => match (self.selected_row().map(|row| (row.id, row.kind.clone())), self.number(Field::Qty), self.number(Field::Price)) {
                (Some((id, kind)), Some(qty), Some(price)) if kind == "inv" => {
                    let tail = self.payment_tail()?;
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
                        let tail = self.payment_tail()?;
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

    fn pick(&mut self, visible: usize) {
        let index = self.picker_scroll + visible;
        match self.picker {
            Some(PickerFor::Pay) => {
                if let Some(unit) = self.units.get(index).cloned() {
                    self.pay_unit = unit.id.clone();
                    self.status = if unit.id == "zeny" {
                        "Priced in zeny.".to_owned()
                    } else if !unit.enabled {
                        format!("{} selected. The server has not enabled it yet, so listings in it cannot be sent.", unit.label)
                    } else if unit.category == "cosmetic" {
                        "Cosmetic Credits price cosmetics only; the server validates the item. They never convert to zeny or earned credits.".to_owned()
                    } else if unit.category == "earned" {
                        "Credits are earned by playing and are not bought. They never convert to zeny or cosmetic credits.".to_owned()
                    } else if unit.id == "barter" {
                        "Barter: name the item ID you want to be paid in, and how many per unit.".to_owned()
                    } else {
                        format!("Priced in {}. No conversion to other units exists.", unit.label)
                    };
                }
            }
            Some(PickerFor::Filter) => {
                let categories: Vec<&str> = ["currency", "episode", "valuable", "barter", "earned", "cosmetic"]
                    .into_iter()
                    .filter(|category| self.units.iter().any(|unit| unit.category == *category))
                    .collect();
                self.filter = if index == 0 {
                    Filter::All
                } else if index <= categories.len() {
                    Filter::Category(categories[index - 1].to_owned())
                } else {
                    match self.units.get(index - 1 - categories.len()) {
                        Some(unit) => Filter::Unit(unit.id.clone()),
                        None => return,
                    }
                };
                self.scroll = 0;
                self.selected = None;
            }
            None => return,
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
                Some(tab.load_intent(&self.search))
            }
            Hit::Field(field) => {
                self.focus = Some(field);
                self.picker = None;
                None
            }
            Hit::UnitPicker | Hit::FilterPicker => {
                let want = if hit == Hit::UnitPicker { PickerFor::Pay } else { PickerFor::Filter };
                self.picker = if self.picker == Some(want) { None } else { Some(want) };
                self.picker_scroll = 0;
                self.focus = None;
                None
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
                None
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
                if self.scroll + VISIBLE < self.view().len() {
                    self.scroll += VISIBLE;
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
            let max = self.view().len().saturating_sub(VISIBLE);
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
        };
    }

    /// Enter in a field: search on Browse's search box, else the primary action.
    pub fn enter(&mut self) -> Option<String> {
        if self.focus == Some(Field::Search) {
            return Some(Tab::Browse.load_intent(&self.search));
        }
        self.primary_intent()
    }

    /// The balances line: earned and cosmetic credits stay visibly
    /// separate, Blessings and the chosen unit beside them. Unknown is
    /// "—" (the server has not sent it), never a guessed zero.
    fn balances_line(&self) -> String {
        let show = |id: &str| match self.unit(id) {
            Some(unit) => format!("{}: {}", unit.label, unit.balance.map_or_else(|| "—".to_owned(), group)),
            None => String::new(),
        };
        let mut parts = vec![show("credits_earned"), show("credits_cosmetic"), show("blessings")];
        if !["zeny", "credits_earned", "credits_cosmetic", "blessings", "barter"].contains(&self.pay_unit.as_str()) {
            parts.push(show(&self.pay_unit));
        }
        parts.retain(|part| !part.is_empty());
        format!("{}   (units never convert)", parts.join("   "))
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
        for (hit, corner, width, _) in self.controls() {
            let name = match hit {
                Hit::UnitPicker => "ah_unit_picker",
                Hit::FilterPicker => "ah_filter_picker",
                _ => "ah_sort",
            };
            boxes.push((name.to_owned(), place(corner, [width, CONTROL_H])));
        }
        if self.picker.is_some() {
            for visible in 0..PICKER_VISIBLE.min(self.picker_entries().len().saturating_sub(self.picker_scroll)) {
                let (corner, size) = Self::picker_row_box(visible);
                boxes.push((format!("ah_picker_row_{visible}"), place(corner, size)));
            }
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
            layer.texts.push((Self::truncate(font, &label, width + 40.0), at([corner[0], corner[1] - 14.0]), MUTED));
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
        // Unit picker / filter and the honest sort, on their own row.
        for (_, corner, width, label) in self.controls() {
            let look = usize::from(contains(at(corner), [width, CONTROL_H], pointer));
            chrome.draw_text_button(layer, font, at(corner), width, &Self::truncate(font, &label, width - 16.0), look);
        }

        // Column headers. The price column names its unit per row.
        let headers: [(&str, f32); 4] = [("Item", 8.0), ("Qty", 300.0), ("Price each (in its unit)", 356.0), ("Seller / note", 512.0)];
        for (label, x) in headers {
            layer.texts.push((label.to_owned(), at([x, LIST_Y - 16.0]), MUTED));
        }
        let view = self.view();
        if view.is_empty() {
            let note =
                if self.rows.is_empty() { "Nothing here yet.".to_owned() } else { format!("Nothing priced in {} here.", self.filter.label(&self.units)) };
            layer.texts.push((note, at([8.0, LIST_Y + 2.0]), MUTED));
        }
        for visible in 0..VISIBLE {
            let Some(&index) = view.get(self.scroll + visible) else { break };
            let row = &self.rows[index];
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
            layer.texts.push((Self::truncate(font, &name, 284.0), at([8.0, y]), TEXT));
            layer.texts.push((group(row.amount), at([300.0, y]), TEXT));
            let price = row.price_label(&self.units);
            if !price.is_empty() {
                layer.texts.push((Self::truncate(font, &price, 148.0), at([356.0, y]), TEXT));
            }
            layer.texts.push((Self::truncate(font, &row.extra, 88.0), at([512.0, y]), MUTED));
        }
        // Scroll arrows (text buttons, narrow).
        chrome.draw_text_button(layer, font, at([WIDTH - 28.0, LIST_Y]), 20.0, "^", 0);
        chrome.draw_text_button(layer, font, at([WIDTH - 28.0, LIST_Y + VISIBLE as f32 * ROW_H - 20.0]), 20.0, "v", 0);

        // Balances, earned vs cosmetic kept apart, above the footer.
        let balances_y = LIST_Y + VISIBLE as f32 * ROW_H + 6.0;
        layer.texts.push((Self::truncate(font, &self.balances_line(), WIDTH - 16.0), at([8.0, balances_y]), MUTED));

        // The unit picker overlay: opaque backing (chrome.border is near
        // opaque), category + availability per entry, over the list.
        if self.picker.is_some() {
            let [picker_x, picker_y, picker_w, picker_h] = Self::picker_box();
            layer.sprites.push((&chrome.border, at([picker_x, picker_y]), [picker_w, picker_h]));
            let title = match self.picker {
                Some(PickerFor::Pay) => "Price in which unit? (no conversion between units)",
                _ => "Show rows priced in...",
            };
            layer.texts.push((title.to_owned(), at([picker_x + 6.0, picker_y + 3.0]), TEXT));
            let entries = self.picker_entries();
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
        chrome.draw_footer(layer, at([0.0, HEIGHT]), WIDTH, FOOTER);
        layer.texts.push((Self::truncate(font, &self.status, WIDTH - 110.0), at([8.0, footer_y + 7.0]), TEXT));
        let count = format!("{} of {} rows", view.len(), self.rows.len());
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
        assert_eq!(window.rows[0].unit_id, "zeny", "v1 rows without a unit tail are zeny");
        assert_eq!(window.rows[0].price_label(&window.units), "500z");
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

    #[test]
    fn unit_lines_enable_balance_and_extend_the_catalogue() {
        let mut window = window_with(&[
            "BEGIN\tsell\tok",
            "UNIT\tmora_coin\tepisode\tMora Coin\t6380\t42\t1",
            "UNIT\tcredits_earned\tearned\tCredits (earned in game)\t0\t1200\t1",
            "UNIT\tcredits_cosmetic\tcosmetic\tCosmetic Credits\t0\t7\t1",
            "UNIT\tnew_episode_token\tepisode\tNew Episode Token\t1000999\t3\t1",
            "ROW\tinv\t5\t909\tJellopy\t10\t0\t\t0",
            "END",
        ]);
        let mora = window.unit("mora_coin").unwrap();
        assert!(mora.enabled);
        assert_eq!(mora.balance, Some(42));
        assert!(window.unit("new_episode_token").is_some(), "server can extend the catalogue without a client patch");
        assert!(window.balances_line().contains("Credits (earned in game): 1,200"));
        assert!(window.balances_line().contains("Cosmetic Credits: 7"));
        assert!(window.balances_line().contains("Blessings: —"), "unknown balance is never a guessed zero");

        // Pricing in an enabled episode unit sends the v2 tail.
        window.pay_unit = "mora_coin".to_owned();
        window.click(Hit::Row(0));
        window.price = "3".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("list\t5\t10\t3\tmora_coin\t6380"));
    }

    #[test]
    fn unenabled_units_are_shown_but_never_sent_or_converted() {
        let mut window = window_with(&["BEGIN\tsell\tok", "ROW\tinv\t5\t909\tJellopy\t10\t0\t\t0", "END"]);
        for unit in ["blessings", "credits_earned", "credits_cosmetic", "barter", "gray_shard"] {
            window.pay_unit = unit.to_owned();
            window.click(Hit::Row(0));
            window.price = "2".to_owned();
            window.pay_item = "909".to_owned();
            assert_eq!(window.click(Hit::Primary), None, "{unit} must not be sent before the server enables it");
            assert!(window.status.contains("not enabled by the server yet"), "{}", window.status);
        }
    }

    #[test]
    fn barter_and_blessings_intents_when_enabled() {
        let mut window = window_with(&[
            "BEGIN\torders\tok",
            "UNIT\tbarter\tbarter\tBarter (name an item)\t0\t-1\t1",
            "UNIT\tblessings\tvaluable\tBlessings\t6635\t9\t1",
            "END",
        ]);
        window.pay_unit = "barter".to_owned();
        window.item = "4001".to_owned();
        window.qty = "1".to_owned();
        window.price = "2".to_owned();
        assert_eq!(window.click(Hit::Primary), None, "barter without a pay item is refused locally");
        window.pay_item = "12103".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("order_create\t4001\t1\t2\tbarter\t12103"));

        window.pay_unit = "blessings".to_owned();
        window.price = "4".to_owned();
        assert_eq!(window.click(Hit::Primary).as_deref(), Some("order_create\t4001\t1\t4\tblessings\t6635"));
    }

    #[test]
    fn rows_name_their_unit_and_filter_and_sort_stay_honest() {
        let mut window = window_with(&[
            "BEGIN\tbrowse\tok",
            "ROW\tlisting\t1\t909\tJellopy\t10\t500\tA\t0\tzeny\t0\t",
            "ROW\tlisting\t2\t909\tJellopy\t10\t3\tB\t0\tmora_coin\t6380\tMora Coin",
            "ROW\tlisting\t3\t909\tJellopy\t10\t100\tC\t0\tzeny\t0\t",
            "ROW\tlisting\t4\t909\tJellopy\t10\t1\tD\t0\tmora_coin\t6380\tMora Coin",
            "ROW\tlisting\t5\t909\tJellopy\t10\t2\tE\t0\tblessings\t6635\tBlessings",
            "END",
        ]);
        assert_eq!(window.rows[1].price_label(&window.units), "3 x Mora Coin");
        assert_eq!(window.rows[4].price_label(&window.units), "2 x Blessings");

        // Price sort groups by unit; 1 Mora Coin never outranks 100z.
        window.sort = Sort::PriceLow;
        let ids: Vec<u64> = window.view().iter().map(|&index| window.rows[index].id).collect();
        assert_eq!(ids, vec![3, 1, 4, 2, 5]);

        window.filter = Filter::Category("episode".to_owned());
        let ids: Vec<u64> = window.view().iter().map(|&index| window.rows[index].id).collect();
        assert_eq!(ids, vec![4, 2]);
        window.filter = Filter::Unit("blessings".to_owned());
        assert_eq!(window.view().len(), 1);
    }

    #[test]
    fn picker_chooses_pay_unit_and_filter() {
        let mut window = window_with(&["BEGIN\tsell\tok", "END"]);
        window.click(Hit::UnitPicker);
        assert_eq!(window.picker, Some(PickerFor::Pay));
        let blessings = window.units.iter().position(|unit| unit.id == "blessings").unwrap();
        window.click(Hit::PickerRow(blessings));
        assert_eq!(window.pay_unit, "blessings");
        assert!(window.status.contains("not enabled"));

        window.click(Hit::Tab(0));
        window.click(Hit::FilterPicker);
        window.click(Hit::PickerRow(2)); // All + currency, then episode
        assert_eq!(window.filter, Filter::Category("episode".to_owned()));
    }

    #[test]
    fn footer_and_picker_cover_their_boxes() {
        // Friheim footer rule: the opaque strip spans the full width and
        // reaches the window's bottom edge, over the 40% body.
        assert_eq!(Window::footer_box(), [0.0, HEIGHT - FOOTER, WIDTH, FOOTER]);
        assert!(LIST_Y + VISIBLE as f32 * ROW_H + 24.0 <= HEIGHT - FOOTER, "list + balances clear the footer");
        let [x, y, width, height] = Window::picker_box();
        assert!(x >= 0.0 && x + width <= WIDTH && y + height <= HEIGHT - FOOTER, "picker stays inside, clear of the footer");
        assert!(y + 20.0 + PICKER_VISIBLE as f32 * ROW_H <= y + height);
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
