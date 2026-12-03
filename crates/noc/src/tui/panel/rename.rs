//! Renaming in the row, Shift+F6.

use noc_vfs::{DirEntry, Location};

use crate::tui::dialog::Field;

use super::{Panel, Renaming, Row, child, stem_chars};

impl Panel {
    /// Keeps the cursor on the entry being renamed, or stops renaming it once it is not shown.
    pub(super) fn keep_renaming(&mut self) {
        let Some(renaming) = &self.renaming else {
            return;
        };
        let row = (0..self.rows()).find(|&index| match (self.row(index), &renaming.name) {
            (Some(Row::Parent(this)), None) => this.is_some(),
            (Some(Row::Entry(entry)), Some(name)) => entry.name == *name,
            _ => false,
        });
        match row {
            Some(row) => self.cursor = row,
            None => self.renaming = None,
        }
    }

    /// Starts renaming the entry under the cursor in its row, or on `..` the directory shown:
    /// the field holds its name, in Insert mode, with the cursor before the last extension of a
    /// file. `false` on `..` where that directory is not known, volumes, and hosts, and for a
    /// name that is not UTF-8, which the field could not give back.
    pub(crate) fn start_rename(&mut self) -> bool {
        let Some((name, entry)) = self.renamable() else {
            return false;
        };
        let Ok(text) = std::str::from_utf8(&entry.name) else {
            return false;
        };
        let field = Field::at(text, stem_chars(text, entry.is_dir_like()));
        self.renaming = Some(Renaming { name, field });
        self.search = None;
        true
    }

    /// Starts renaming `from` again, in its row, `..` for the directory shown, with `text` in the
    /// field and its cursor before its last extension; the cursor of the panel goes to it.
    /// `false` if it is not shown.
    pub(crate) fn rename_again(&mut self, from: &Location, text: &str) -> bool {
        let at = |index| match self.row(index) {
            Some(Row::Parent(_)) => self.location == *from,
            Some(Row::Entry(entry)) => child(&self.location, &entry.name) == *from,
            None => false,
        };
        let Some(row) = (0..self.rows()).find(|&index| at(index)) else {
            return false;
        };
        self.cursor = row;
        let Some((name, entry)) = self.renamable() else {
            return false;
        };
        let field = Field::at(text, stem_chars(text, entry.is_dir_like()));
        self.renaming = Some(Renaming { name, field });
        self.search = None;
        true
    }

    /// What renaming in the row under the cursor renames: the name of its entry, or `None` on
    /// `..` for the directory shown; and that entry.
    fn renamable(&self) -> Option<(Option<Vec<u8>>, &DirEntry)> {
        if self.veiled() {
            return None;
        }
        match self.row(self.cursor)? {
            Row::Entry(entry) => Some((Some(entry.name.clone()), entry)),
            Row::Parent(this) => this.map(|this| (None, this)),
        }
    }

    /// Whether an entry is being renamed.
    pub(crate) fn renaming(&self) -> bool {
        self.renaming.is_some()
    }

    /// The field with the new name, while an entry is being renamed.
    pub(crate) fn rename_field(&mut self) -> Option<&mut Field> {
        self.renaming.as_mut().map(|renaming| &mut renaming.field)
    }

    /// The field with the new name, to read, while an entry is being renamed.
    pub(crate) fn rename_field_ref(&self) -> Option<&Field> {
        self.renaming.as_ref().map(|renaming| &renaming.field)
    }

    /// Stops renaming: what is renamed, and the text of the field.
    pub(crate) fn end_rename(&mut self) -> Option<(Location, String)> {
        let renaming = self.renaming.take()?;
        let from = match &renaming.name {
            Some(name) => child(&self.location, name),
            None => self.location.clone(),
        };
        Some((from, renaming.field.text().to_owned()))
    }
}
