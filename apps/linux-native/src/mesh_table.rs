//! The columns of the members table as the user set them: which are shown, in what order and how wide, kept
//! between runs. This is the table's own memory (docs/ui-ux.md, N17): the page draws what [`Layout`] says, the
//! menu of the columns changes it, and "Restore defaults" is [`Layout::standard`].
//!
//! The member column is not part of it: it is always first and takes the room that is left. The latency column
//! is always last (numbers are right-aligned against the table's edge, and the lines of the other regions end in
//! it too), so only the three columns between them change places.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

/// A column after the member's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Address,
    Connection,
    Transport,
    Latency,
}

impl Column {
    /// Every column, in the standard order.
    pub const ALL: [Column; 4] = [
        Column::Address,
        Column::Connection,
        Column::Transport,
        Column::Latency,
    ];

    /// The name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Column::Address => "address",
            Column::Connection => "connection",
            Column::Transport => "transport",
            Column::Latency => "latency",
        }
    }

    /// The column with this name in the settings file.
    pub fn from_id(id: &str) -> Option<Column> {
        Column::ALL.into_iter().find(|column| column.id() == id)
    }

    /// The id of the column's name in the catalogue.
    pub fn title_id(self) -> &'static str {
        match self {
            Column::Address => "mesh.address",
            Column::Connection => "mesh.column.connection",
            Column::Transport => "mesh.column.transport",
            Column::Latency => "mesh.column.latency",
        }
    }

    /// What the table is sorted by when this column's name is pressed (a [`crate::mesh::Query::SORTS`] id), or
    /// `None` for a column the daemon cannot sort by.
    pub fn sort(self) -> Option<&'static str> {
        match self {
            Column::Address => Some("address"),
            Column::Latency => Some("latency"),
            Column::Connection | Column::Transport => None,
        }
    }

    /// Numbers stand against the right edge.
    pub fn right(self) -> bool {
        self == Column::Latency
    }

    /// The width of the column in characters.
    pub fn chars(self, width: Width) -> i32 {
        let (narrow, normal, wide) = match self {
            Column::Address => (14, 18, 24),
            Column::Connection => (12, 16, 22),
            Column::Transport => (4, 5, 8),
            Column::Latency => (6, 8, 11),
        };
        match width {
            Width::Narrow => narrow,
            Width::Normal => normal,
            Width::Wide => wide,
        }
    }

    /// Whether the column can change places with its neighbours.
    pub fn movable(self) -> bool {
        self != Column::Latency
    }
}

/// How wide a column is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    Narrow,
    Normal,
    Wide,
}

impl Width {
    /// The widths, narrowest first.
    pub const ALL: [Width; 3] = [Width::Narrow, Width::Normal, Width::Wide];

    /// The name in the settings file and in the menu's actions.
    pub fn id(self) -> &'static str {
        match self {
            Width::Narrow => "narrow",
            Width::Normal => "normal",
            Width::Wide => "wide",
        }
    }

    /// The width with this name.
    pub fn from_id(id: &str) -> Option<Width> {
        Width::ALL.into_iter().find(|width| width.id() == id)
    }

    /// The id of the width's name in the catalogue.
    pub fn title_id(self) -> &'static str {
        match self {
            Width::Narrow => "mesh.columns.narrow",
            Width::Normal => "mesh.columns.normal",
            Width::Wide => "mesh.columns.wide",
        }
    }
}

/// One column as set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub column: Column,
    pub visible: bool,
    pub width: Width,
}

/// The columns after the member's, in the order they are drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    entries: Vec<Entry>,
}

impl Layout {
    /// The columns as they are before the user changes anything.
    pub fn standard() -> Self {
        Self {
            entries: Column::ALL
                .into_iter()
                .map(|column| Entry {
                    column,
                    visible: true,
                    width: Width::Normal,
                })
                .collect(),
        }
    }

    /// Every column, shown or not, in order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The columns that are shown, in order.
    pub fn shown(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|entry| entry.visible)
    }

    /// The setting of a column.
    pub fn entry(&self, column: Column) -> Entry {
        self.entries
            .iter()
            .copied()
            .find(|entry| entry.column == column)
            .unwrap_or(Entry {
                column,
                visible: true,
                width: Width::Normal,
            })
    }

    /// Whether this is [`Layout::standard`].
    pub fn is_standard(&self) -> bool {
        *self == Layout::standard()
    }

    pub fn set_visible(&mut self, column: Column, visible: bool) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.column == column) {
            entry.visible = visible;
        }
    }

    pub fn set_width(&mut self, column: Column, width: Width) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.column == column) {
            entry.width = width;
        }
    }

    /// Whether the column has a neighbour to change places with on that side.
    pub fn can_shift(&self, column: Column, earlier: bool) -> bool {
        let Some(place) = self.entries.iter().position(|entry| entry.column == column) else {
            return false;
        };
        if !column.movable() {
            return false;
        }
        if earlier {
            place > 0
        } else {
            self.entries
                .get(place + 1)
                .is_some_and(|next| next.column.movable())
        }
    }

    /// Moves the column one place earlier or later; nothing happens where it cannot go.
    pub fn shift(&mut self, column: Column, earlier: bool) {
        if !self.can_shift(column, earlier) {
            return;
        }
        if let Some(place) = self.entries.iter().position(|entry| entry.column == column) {
            let other = if earlier { place - 1 } else { place + 1 };
            self.entries.swap(place, other);
        }
    }

    /// The settings as they are written to the file.
    pub fn to_json(&self) -> Value {
        json!({
            "columns": self.entries.iter().map(|entry| json!({
                "id": entry.column.id(),
                "visible": entry.visible,
                "width": entry.width.id(),
            })).collect::<Vec<_>>(),
        })
    }

    /// Reads the settings. What is not understood is left as it is in [`Layout::standard`]: a column that is not
    /// named keeps its place after the named ones, an unknown name or width is skipped, and a column that is
    /// not movable is put back at the end.
    pub fn from_json(value: &Value) -> Self {
        let mut layout = Layout::standard();
        let Some(list) = value.get("columns").and_then(Value::as_array) else {
            return layout;
        };
        let mut entries: Vec<Entry> = Vec::new();
        for item in list {
            let Some(column) = item
                .get("id")
                .and_then(Value::as_str)
                .and_then(Column::from_id)
            else {
                continue;
            };
            if entries.iter().any(|entry| entry.column == column) {
                continue;
            }
            entries.push(Entry {
                column,
                visible: item.get("visible").and_then(Value::as_bool).unwrap_or(true),
                width: item
                    .get("width")
                    .and_then(Value::as_str)
                    .and_then(Width::from_id)
                    .unwrap_or(Width::Normal),
            });
        }
        for entry in layout.entries.drain(..) {
            if !entries.iter().any(|known| known.column == entry.column) {
                entries.push(entry);
            }
        }
        // The latency stays last whatever the file says.
        if let Some(place) = entries
            .iter()
            .position(|entry| entry.column == Column::Latency)
        {
            let latency = entries.remove(place);
            entries.push(latency);
        }
        layout.entries = entries;
        layout
    }
}

/// The name of the members table in the settings file.
pub const MEMBERS: &str = "members";

/// The settings file: `mesh-tables.json` in the user's configuration folder, or `None` without a home.
pub fn settings_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".config"))
        })?;
    Some(base.join("anixops-net").join("mesh-tables.json"))
}

/// The layout of a table kept in `file`; the standard one when there is none or it cannot be read.
pub fn load_from(file: &Path, table: &str) -> Layout {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Layout::standard();
    };
    let Ok(root) = serde_json::from_str::<Value>(&text) else {
        return Layout::standard();
    };
    root.get(table)
        .map_or_else(Layout::standard, Layout::from_json)
}

/// Writes the layout of a table into `file`, leaving the other tables in it as they are. The standard layout is
/// written as an absence, so that "Restore defaults" leaves no trace.
pub fn save_to(file: &Path, table: &str, layout: &Layout) -> std::io::Result<()> {
    let mut root = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| match value {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_else(Map::new);
    if layout.is_standard() {
        root.remove(table);
    } else {
        root.insert(table.to_owned(), layout.to_json());
    }
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let text = serde_json::to_vec_pretty(&Value::Object(root)).map_err(std::io::Error::other)?;
    std::fs::write(file, text)
}

/// The members table's layout as the user left it.
pub fn load() -> Layout {
    settings_file().map_or_else(Layout::standard, |file| load_from(&file, MEMBERS))
}

/// Keeps the members table's layout. A folder that cannot be written is not worth a message: the table keeps
/// working and the setting is not kept.
pub fn save(layout: &Layout) {
    if let Some(file) = settings_file() {
        let _ = save_to(&file, MEMBERS, layout);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_standard_layout_shows_every_column_in_order() {
        let layout = Layout::standard();
        let order: Vec<Column> = layout.shown().map(|entry| entry.column).collect();
        assert_eq!(order, Column::ALL.to_vec());
        assert!(layout.is_standard());
    }

    #[test]
    fn columns_change_places_but_the_latency_stays_last() {
        let mut layout = Layout::standard();
        layout.shift(Column::Transport, true);
        let order: Vec<Column> = layout.entries().iter().map(|entry| entry.column).collect();
        assert_eq!(
            order,
            vec![
                Column::Address,
                Column::Transport,
                Column::Connection,
                Column::Latency
            ]
        );
        assert!(!layout.can_shift(Column::Connection, false));
        assert!(!layout.can_shift(Column::Address, true));
        assert!(!layout.can_shift(Column::Latency, true));
        layout.shift(Column::Latency, true);
        assert_eq!(
            layout.entries().last().map(|entry| entry.column),
            Some(Column::Latency)
        );
    }

    #[test]
    fn hiding_and_widening_a_column_is_a_change_from_the_standard() {
        let mut layout = Layout::standard();
        layout.set_visible(Column::Transport, false);
        layout.set_width(Column::Address, Width::Wide);
        assert!(!layout.is_standard());
        assert_eq!(layout.shown().count(), 3);
        assert_eq!(layout.entry(Column::Address).width, Width::Wide);
        assert_eq!(Column::Address.chars(Width::Wide), 24);
    }

    #[test]
    fn a_layout_survives_the_file() {
        let mut layout = Layout::standard();
        layout.shift(Column::Connection, true);
        layout.set_visible(Column::Transport, false);
        layout.set_width(Column::Latency, Width::Narrow);
        assert_eq!(Layout::from_json(&layout.to_json()), layout);
    }

    #[test]
    fn what_the_file_gets_wrong_is_read_as_the_standard() {
        assert_eq!(Layout::from_json(&json!(null)), Layout::standard());
        assert_eq!(
            Layout::from_json(&json!({ "columns": 3 })),
            Layout::standard()
        );
        let odd = json!({ "columns": [
            { "id": "latency", "visible": false, "width": "huge" },
            { "id": "nonsense" },
            { "id": "transport" },
            { "id": "transport", "visible": false },
        ] });
        let layout = Layout::from_json(&odd);
        let order: Vec<Column> = layout.entries().iter().map(|entry| entry.column).collect();
        assert_eq!(
            order,
            vec![
                Column::Transport,
                Column::Address,
                Column::Connection,
                Column::Latency
            ]
        );
        assert!(!layout.entry(Column::Latency).visible);
        assert_eq!(layout.entry(Column::Latency).width, Width::Normal);
        assert!(layout.entry(Column::Transport).visible);
    }

    #[test]
    fn the_file_keeps_other_tables_and_forgets_the_standard() {
        let folder =
            std::env::temp_dir().join(format!("anixops-net-mesh-table-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let file = folder.join("nested").join("mesh-tables.json");
        assert_eq!(load_from(&file, "members"), Layout::standard());

        let mut layout = Layout::standard();
        layout.set_visible(Column::Address, false);
        save_to(&file, "members", &layout).unwrap();
        save_to(&file, "subnets", &layout).unwrap();
        assert_eq!(load_from(&file, "members"), layout);

        save_to(&file, "members", &Layout::standard()).unwrap();
        assert_eq!(load_from(&file, "members"), Layout::standard());
        assert_eq!(load_from(&file, "subnets"), layout);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
