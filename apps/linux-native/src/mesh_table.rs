//! The columns of the mesh tables as the user set them: which are shown, in what order and how wide, kept
//! between runs, one setting for each table ([`Table`]). This is the table's own memory (docs/ui-ux.md, N17): the
//! page draws what [`Layout`] says, the menu of the columns changes it, and "Restore defaults" is
//! [`Layout::standard_for`].
//!
//! The first column (the member, the subnet) is not part of it: it is always first and takes the room that is
//! left. The latency column is always last (numbers are right-aligned against the table's edge, and the lines of
//! the other regions end in it too), so only the columns between them change places.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// A table whose columns the user can set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    /// The members.
    Members,
    /// The subnets.
    Subnets,
}

impl Table {
    /// Every table.
    pub const ALL: [Table; 2] = [Table::Members, Table::Subnets];

    /// The name of the table in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Table::Members => "members",
            Table::Subnets => "subnets",
        }
    }

    /// The columns after the first one, in the standard order.
    pub fn columns(self) -> &'static [Column] {
        match self {
            Table::Members => &[
                Column::Address,
                Column::Connection,
                Column::Transport,
                Column::Latency,
            ],
            Table::Subnets => &[
                Column::Type,
                Column::Advertiser,
                Column::Region,
                Column::Latency,
            ],
        }
    }
}

/// A column after the first one (the member's, the subnet's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    /// The members' virtual address.
    Address,
    /// How a member is reached.
    Connection,
    /// TCP or UDP.
    Transport,
    /// The latency; last in every table.
    Latency,
    /// The subnets' type: host group, external network, summary.
    Type,
    /// The member that advertises a subnet.
    Advertiser,
    /// The region of a subnet.
    Region,
}

impl Column {
    /// Every column of every table (the latency once).
    pub const ALL: [Column; 7] = [
        Column::Address,
        Column::Connection,
        Column::Transport,
        Column::Latency,
        Column::Type,
        Column::Advertiser,
        Column::Region,
    ];

    /// The name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Column::Address => "address",
            Column::Connection => "connection",
            Column::Transport => "transport",
            Column::Latency => "latency",
            Column::Type => "type",
            Column::Advertiser => "advertiser",
            Column::Region => "region",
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
            Column::Type => "mesh.column.type",
            Column::Advertiser => "mesh.column.advertiser",
            Column::Region => "mesh.region",
        }
    }

    /// What the table is sorted by when this column's name is pressed (a [`crate::mesh::Query::SORTS`] id for the
    /// members, one of [`crate::mesh::SUBNET_SORTS`] for the subnets), or `None` for a column that cannot be
    /// sorted by: the core sorts the members by name, address and latency only.
    pub fn sort(self, table: Table) -> Option<&'static str> {
        match (table, self) {
            (_, Column::Latency) => Some("latency"),
            (Table::Members, Column::Address) => Some("address"),
            (Table::Members, _) => None,
            (Table::Subnets, Column::Type) => Some("type"),
            (Table::Subnets, Column::Advertiser) => Some("advertiser"),
            (Table::Subnets, Column::Region) => Some("region"),
            (Table::Subnets, _) => None,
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
            Column::Type => (12, 16, 22),
            Column::Advertiser => (10, 14, 20),
            Column::Region => (10, 14, 18),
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

/// The columns of one table after the first one, in the order they are drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    table: Table,
    entries: Vec<Entry>,
}

impl Layout {
    /// The members' columns as they are before the user changes anything.
    pub fn standard() -> Self {
        Self::standard_for(Table::Members)
    }

    /// The columns of a table as they are before the user changes anything.
    pub fn standard_for(table: Table) -> Self {
        Self {
            table,
            entries: table
                .columns()
                .iter()
                .map(|column| Entry {
                    column: *column,
                    visible: true,
                    width: Width::Normal,
                })
                .collect(),
        }
    }

    /// The table these columns are of.
    pub fn table(&self) -> Table {
        self.table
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

    /// Whether this is [`Layout::standard_for`] its table.
    pub fn is_standard(&self) -> bool {
        *self == Layout::standard_for(self.table)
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

    /// Reads the settings of the members table; see [`Layout::from_json_for`].
    pub fn from_json(value: &Value) -> Self {
        Self::from_json_for(Table::Members, value)
    }

    /// Reads the settings of a table. What is not understood is left as it is in [`Layout::standard_for`]: a
    /// column that is not named keeps its place after the named ones, an unknown name or width is skipped, a
    /// column that is not of the table is skipped, and a column that is not movable is put back at the end.
    pub fn from_json_for(table: Table, value: &Value) -> Self {
        let mut layout = Layout::standard_for(table);
        let Some(list) = value.get("columns").and_then(Value::as_array) else {
            return layout;
        };
        let mut entries: Vec<Entry> = Vec::new();
        for item in list {
            let Some(column) = item
                .get("id")
                .and_then(Value::as_str)
                .and_then(Column::from_id)
                .filter(|column| table.columns().contains(column))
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
pub fn load_from(file: &Path, table: Table) -> Layout {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Layout::standard_for(table);
    };
    let Ok(root) = serde_json::from_str::<Value>(&text) else {
        return Layout::standard_for(table);
    };
    root.get(table.key()).map_or_else(
        || Layout::standard_for(table),
        |value| Layout::from_json_for(table, value),
    )
}

/// Writes the layout of its table into `file`, leaving the other tables in it as they are. The standard layout is
/// written as an absence, so that "Restore defaults" leaves no trace.
pub fn save_to(file: &Path, layout: &Layout) -> std::io::Result<()> {
    let table = layout.table().key();
    let mut root = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| match value {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default();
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

/// A table's layout as the user left it.
pub fn load(table: Table) -> Layout {
    settings_file().map_or_else(
        || Layout::standard_for(table),
        |file| load_from(&file, table),
    )
}

/// Keeps a table's layout. A folder that cannot be written is not worth a message: the table keeps working and
/// the setting is not kept.
pub fn save(layout: &Layout) {
    if let Some(file) = settings_file() {
        let _ = save_to(&file, layout);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_standard_layout_shows_every_column_in_order() {
        let layout = Layout::standard();
        let order: Vec<Column> = layout.shown().map(|entry| entry.column).collect();
        assert_eq!(order, Table::Members.columns().to_vec());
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
        assert_eq!(load_from(&file, Table::Members), Layout::standard());

        let mut members = Layout::standard();
        members.set_visible(Column::Address, false);
        let mut subnets = Layout::standard_for(Table::Subnets);
        subnets.set_visible(Column::Region, false);
        subnets.shift(Column::Advertiser, true);
        save_to(&file, &members).unwrap();
        save_to(&file, &subnets).unwrap();
        // Each table has its own key, and one does not read the other's.
        assert_eq!(load_from(&file, Table::Members), members);
        assert_eq!(load_from(&file, Table::Subnets), subnets);
        let text = std::fs::read_to_string(&file).unwrap();
        let root: Value = serde_json::from_str(&text).unwrap();
        assert!(root.get("members").is_some() && root.get("subnets").is_some());

        save_to(&file, &Layout::standard()).unwrap();
        assert_eq!(load_from(&file, Table::Members), Layout::standard());
        assert_eq!(load_from(&file, Table::Subnets), subnets);
        save_to(&file, &Layout::standard_for(Table::Subnets)).unwrap();
        assert_eq!(
            load_from(&file, Table::Subnets),
            Layout::standard_for(Table::Subnets)
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_subnets_have_their_own_columns_and_the_latency_is_last_in_both() {
        let layout = Layout::standard_for(Table::Subnets);
        assert_eq!(layout.table(), Table::Subnets);
        let order: Vec<Column> = layout.shown().map(|entry| entry.column).collect();
        assert_eq!(
            order,
            vec![
                Column::Type,
                Column::Advertiser,
                Column::Region,
                Column::Latency
            ]
        );
        assert!(layout.is_standard());
        // A members' layout is not the subnets' standard, and the other way round.
        assert_ne!(layout, Layout::standard());
        for table in Table::ALL {
            assert_eq!(table.columns().last(), Some(&Column::Latency));
            assert!(!Column::Latency.movable());
        }
        let mut moved = layout.clone();
        moved.shift(Column::Region, true);
        assert!(!moved.is_standard());
        assert_eq!(
            moved
                .entries()
                .iter()
                .map(|entry| entry.column)
                .collect::<Vec<_>>(),
            vec![
                Column::Type,
                Column::Region,
                Column::Advertiser,
                Column::Latency
            ]
        );
        assert!(!moved.can_shift(Column::Advertiser, false));
    }

    #[test]
    fn a_table_does_not_take_in_another_table_s_columns() {
        // The members' file names a subnets column and the other way round: they are skipped, not shown.
        let odd = json!({ "columns": [
            { "id": "region", "visible": false },
            { "id": "address", "width": "wide" },
        ] });
        let members = Layout::from_json_for(Table::Members, &odd);
        assert_eq!(
            members
                .entries()
                .iter()
                .map(|entry| entry.column)
                .collect::<Vec<_>>(),
            vec![
                Column::Address,
                Column::Connection,
                Column::Transport,
                Column::Latency
            ]
        );
        assert_eq!(members.entry(Column::Address).width, Width::Wide);
        let subnets = Layout::from_json_for(Table::Subnets, &odd);
        assert!(!subnets.entry(Column::Region).visible);
        assert_eq!(
            subnets
                .entries()
                .iter()
                .map(|entry| entry.column)
                .collect::<Vec<_>>(),
            vec![
                Column::Region,
                Column::Type,
                Column::Advertiser,
                Column::Latency
            ]
        );
    }

    #[test]
    fn what_each_column_sorts_by() {
        assert_eq!(Column::Address.sort(Table::Members), Some("address"));
        assert_eq!(Column::Connection.sort(Table::Members), None);
        assert_eq!(Column::Transport.sort(Table::Members), None);
        assert_eq!(Column::Latency.sort(Table::Members), Some("latency"));
        for (column, id) in [
            (Column::Type, "type"),
            (Column::Advertiser, "advertiser"),
            (Column::Region, "region"),
            (Column::Latency, "latency"),
        ] {
            assert_eq!(column.sort(Table::Subnets), Some(id));
            assert!(crate::mesh::SUBNET_SORTS.contains(&id));
        }
        for column in Table::Members.columns() {
            if let Some(id) = column.sort(Table::Members) {
                assert!(crate::mesh::Query::SORTS.contains(&id));
            }
        }
        // Ids of the columns are unique, so the settings file can tell them apart.
        let mut ids: Vec<&str> = Column::ALL.iter().map(|column| column.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), Column::ALL.len());
    }
}
