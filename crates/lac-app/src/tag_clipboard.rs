//! Copying and pasting tag cells of the track list (Edit > Copy tags,
//! Edit > Paste tags).
//!
//! A copy takes a block of cells: every row and every tag column that has
//! a selected cell. It goes to the system clipboard as tab-separated text,
//! one line per track, so it can be pasted into a spreadsheet or a text
//! editor, and text copied from there can be pasted into the list.
//!
//! Pasting what the list copied itself puts each value into the **same
//! field** it came from, wherever the cursor is in the target row: the
//! artist copied from one track becomes the artist of another. Text from
//! elsewhere carries no field names, so it is laid out like in a
//! spreadsheet, its first column in the cursor's column.
//!
//! One copied track pastes into every selected row; several copied tracks
//! paste into consecutive rows from the first selected one. A paste is one
//! undo step, and like typing into a cell, a value equal to what the cell
//! shows without a change removes the change ([`crate::track_list::edit`]).

use lac_core::{TagField, TagValueError, Tags};

use crate::editor::Editor;
use crate::track_list::{COLUMNS, Row, edit, track_of_row};

/// Copied tag cells: one entry of `values` per track (list row), with one
/// value per entry of `fields`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagClip {
    /// The field of each column, `None` for a column that is not pasted
    /// anywhere (text from elsewhere that reaches past the tag columns).
    pub fields: Vec<Option<TagField>>,
    /// The values, row by row.
    pub values: Vec<Vec<String>>,
}

/// Why nothing was pasted.
///
/// The messages are meant to be shown to the user as they are.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PasteError {
    /// The clipboard holds no text, or only empty lines.
    #[error("the clipboard holds nothing to paste")]
    Empty,
    /// No row of the list is selected.
    #[error("select the tracks to paste into first")]
    NoTarget,
    /// A value does not fit its field, e.g. a word for a track number.
    #[error("{}: {error}", field.label())]
    Value {
        /// The field the value was meant for.
        field: TagField,
        /// What is wrong with the value.
        error: TagValueError,
    },
}

impl TagClip {
    /// Copies the cells of `rows` (the list as [`crate::track_list::rows`]
    /// gives it) that `selected(row, column)` names, `row` counted in the
    /// list and `column` in [`COLUMNS`]. Takes the whole block of rows and
    /// columns that hold a selected cell, so a selection of separate cells
    /// copies the cells between them too. `None` if no tag cell is selected.
    pub fn copy(rows: &[Row], selected: impl Fn(usize, usize) -> bool) -> Option<Self> {
        let cols: Vec<usize> = (0..COLUMNS.len())
            .filter(|&c| (0..rows.len()).any(|r| selected(r, c)))
            .collect();
        let picked: Vec<&Row> = rows
            .iter()
            .enumerate()
            .filter(|&(r, _)| cols.iter().any(|&c| selected(r, c)))
            .map(|(_, row)| row)
            .collect();
        if picked.is_empty() {
            return None;
        }
        Some(TagClip {
            fields: cols.iter().map(|&c| Some(COLUMNS[c])).collect(),
            values: picked
                .iter()
                .map(|row| cols.iter().map(|&c| row.cells[c].text.clone()).collect())
                .collect(),
        })
    }

    /// The clip as text for the clipboard: tab-separated values, one line
    /// per track. Tabs and line breaks inside a value (a comment may have
    /// them) become spaces, as the format has no quoting that every
    /// program reads alike.
    pub fn to_text(&self) -> String {
        self.values
            .iter()
            .map(|row| {
                row.iter()
                    .map(|v| v.replace(['\t', '\r', '\n'], " "))
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .map(|line| line + "\n")
            .collect()
    }

    /// Text from the clipboard, as values without fields: lines split at
    /// tabs. `\r\n` line ends (Windows) count as one; the line break after
    /// the last line is optional.
    pub fn parse_values(text: &str) -> Vec<Vec<String>> {
        let text = text.strip_suffix('\n').unwrap_or(text);
        let text = text.strip_suffix('\r').unwrap_or(text);
        if text.is_empty() {
            return Vec::new();
        }
        text.split('\n')
            .map(|line| {
                let line = line.strip_suffix('\r').unwrap_or(line);
                line.split('\t').map(str::to_string).collect()
            })
            .collect()
    }

    /// What to paste for clipboard `text`: `own`, the list's last copy,
    /// if the clipboard still holds it (so its values go into their
    /// fields), else the text's values laid out from column `first` of
    /// [`COLUMNS`] on (negative: left of the tag columns, which those
    /// values are not pasted into).
    pub fn for_text(text: &str, own: Option<&TagClip>, first: isize) -> TagClip {
        let values = Self::parse_values(text);
        if let Some(own) = own
            && Self::parse_values(&own.to_text()) == values
        {
            return own.clone();
        }
        let width = values.iter().map(Vec::len).max().unwrap_or(0);
        let fields = (0..width)
            .map(|i| {
                usize::try_from(first + i as isize)
                    .ok()
                    .and_then(|c| COLUMNS.get(c).copied())
            })
            .collect();
        TagClip { fields, values }
    }

    /// Pastes into the tracks shown in list rows `targets` (sorted, as the
    /// list's selection gives them), with `source` the source's tags: one
    /// copied row into every target row, several into consecutive rows
    /// from the first target on (as far as the list goes). One undo step;
    /// nothing changes on an error. Returns the number of tracks pasted
    /// into, 0 if all already had the values.
    pub fn paste(
        &self,
        editor: &mut Editor,
        source: &Tags,
        targets: &[usize],
    ) -> Result<usize, PasteError> {
        if self.values.iter().all(|r| r.iter().all(String::is_empty))
            || !self.fields.iter().any(Option::is_some)
        {
            return Err(PasteError::Empty);
        }
        let &first = targets.first().ok_or(PasteError::NoTarget)?;
        let pairs: Vec<(usize, &Vec<String>)> = if self.values.len() == 1 {
            targets.iter().map(|&r| (r, &self.values[0])).collect()
        } else {
            self.values
                .iter()
                .enumerate()
                .map(|(i, v)| (first + i, v))
                .collect()
        };
        // Edited on a copy, so that the whole paste becomes one undo step
        // and an invalid value leaves everything as it was.
        let mut next = editor.clone();
        let mut tracks = 0;
        for (row, values) in pairs {
            let Some(index) = track_of_row(&next, row) else {
                continue;
            };
            let mut changed = false;
            for (field, value) in self.fields.iter().zip(values) {
                let Some(field) = *field else { continue };
                changed |= edit(&mut next, source, index, field, value, false)
                    .map_err(|error| PasteError::Value { field, error })?;
            }
            tracks += usize::from(changed);
        }
        if tracks > 0 {
            editor.replace_edits(next.edits().clone());
        }
        Ok(tracks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track_list::rows;

    fn source() -> Tags {
        Tags {
            title: Some("Lecture".into()),
            artist: Some("Prof".into()),
            ..Tags::default()
        }
    }

    fn col(f: TagField) -> usize {
        COLUMNS.iter().position(|&c| c == f).expect("column")
    }

    fn texts(e: &Editor, f: TagField) -> Vec<String> {
        rows(e, &source(), 1000)
            .into_iter()
            .map(|r| r.cells[col(f)].text.clone())
            .collect()
    }

    /// Three tracks; the second has its own artist and album.
    fn editor() -> Editor {
        let mut e = Editor::new(3000);
        e.split_at_all([1000, 2000]);
        e.set_track_tag(1, TagField::Artist, "Guest")
            .expect("valid");
        e.set_track_tag(1, TagField::Album, "Talks").expect("valid");
        e
    }

    /// The use case of the request: copy one field of a track and paste
    /// it into the same field of another, one undo step.
    #[test]
    fn a_field_pastes_into_the_same_field_of_another_track() {
        let mut e = editor();
        let r = rows(&e, &source(), 1000);
        let clip =
            TagClip::copy(&r, |row, c| row == 1 && c == col(TagField::Artist)).expect("a cell");
        assert_eq!(clip.to_text(), "Guest\n");
        // The cursor may be in any column: our own copy keeps its field.
        let paste = TagClip::for_text(&clip.to_text(), Some(&clip), 0);
        assert_eq!(paste.paste(&mut e, &source(), &[2]), Ok(1));
        assert_eq!(texts(&e, TagField::Artist), ["Prof", "Guest", "Guest"]);
        assert_eq!(texts(&e, TagField::TrackNumber), ["1", "2", "3"]);
        assert!(e.undo());
        assert_eq!(texts(&e, TagField::Artist), ["Prof", "Guest", "Prof"]);
    }

    /// Several fields of one track go into every selected track.
    #[test]
    fn several_fields_paste_into_every_selected_track() {
        let mut e = editor();
        let before = e.edits().clone();
        let r = rows(&e, &source(), 1000);
        let (a, b) = (col(TagField::Artist), col(TagField::Album));
        let clip = TagClip::copy(&r, |row, c| row == 1 && (c == a || c == b)).expect("cells");
        assert_eq!(clip.fields, [Some(TagField::Artist), Some(TagField::Album)]);
        assert_eq!(clip.paste(&mut e, &source(), &[0, 2]), Ok(2));
        assert_eq!(texts(&e, TagField::Album), ["Talks"; 3]);
        assert_eq!(texts(&e, TagField::Artist), ["Guest"; 3]);
        // Pasting again changes nothing and adds no undo step.
        assert_eq!(clip.paste(&mut e, &source(), &[0, 2]), Ok(0));
        assert!(e.undo());
        assert_eq!(e.edits(), &before, "the paste was one step");
    }

    /// Several tracks paste into consecutive rows, as far as the list
    /// goes; a value equal to the source's removes the change.
    #[test]
    fn several_tracks_paste_into_consecutive_rows() {
        let mut e = editor();
        let r = rows(&e, &source(), 1000);
        let a = col(TagField::Artist);
        let clip = TagClip::copy(&r, |row, c| row <= 1 && c == a).expect("cells");
        assert_eq!(clip.to_text(), "Prof\nGuest\n");
        assert_eq!(clip.paste(&mut e, &source(), &[1]), Ok(2));
        assert_eq!(texts(&e, TagField::Artist), ["Prof", "Prof", "Guest"]);
        // Track 1's artist is the source's again: no change any more.
        assert_eq!(e.edits().track_tags.len(), 2);
        // From the last row only the first copied row fits.
        assert_eq!(clip.paste(&mut e, &source(), &[2]), Ok(1));
        assert_eq!(texts(&e, TagField::Artist), ["Prof"; 3]);
    }

    /// Selected rows copy every tag; text from elsewhere is laid out from
    /// the cursor's column, ignoring what reaches past the tag columns.
    #[test]
    fn whole_rows_and_text_from_elsewhere() {
        let e = editor();
        let r = rows(&e, &source(), 1000);
        let clip = TagClip::copy(&r, |row, _| row == 1).expect("a row");
        assert_eq!(clip.fields.len(), COLUMNS.len());
        assert_eq!(clip.values[0][col(TagField::Album)], "Talks");

        let mut e = editor();
        let text = "Intro\tAlice\r\nOutro\tBob\r\n";
        // Not our copy: the cursor's column decides.
        let paste = TagClip::for_text(text, Some(&clip), col(TagField::Title) as isize);
        assert_eq!(
            paste.fields,
            [Some(TagField::Title), Some(TagField::Artist)]
        );
        assert_eq!(paste.paste(&mut e, &source(), &[0]), Ok(2));
        assert_eq!(texts(&e, TagField::Title), ["Intro", "Outro", "Lecture"]);
        assert_eq!(texts(&e, TagField::Artist), ["Alice", "Bob", "Prof"]);
        // From the start column on, which is no tag: only the second
        // column lands in one (the track number).
        let paste = TagClip::for_text("0:01.000\t5", None, -1);
        assert_eq!(paste.fields, [None, Some(TagField::TrackNumber)]);
        assert_eq!(paste.paste(&mut e, &source(), &[2]), Ok(1));
        assert_eq!(texts(&e, TagField::TrackNumber), ["1", "2", "5"]);
    }

    #[test]
    fn invalid_or_empty_pastes_change_nothing() {
        let mut e = editor();
        let before = e.edits().clone();
        // The title would be fine, the total is no number.
        let bad = TagClip {
            fields: vec![Some(TagField::Title), Some(TagField::TrackTotal)],
            values: vec![vec!["Ok".into(), "many".into()]],
        };
        assert!(matches!(
            bad.paste(&mut e, &source(), &[0]),
            Err(PasteError::Value {
                field: TagField::TrackTotal,
                ..
            })
        ));
        assert_eq!(e.edits(), &before, "nothing pasted");
        assert_eq!(bad.paste(&mut e, &source(), &[]), Err(PasteError::NoTarget));
        let empty = TagClip::for_text("", None, 0);
        assert_eq!(empty.paste(&mut e, &source(), &[0]), Err(PasteError::Empty));
        assert_eq!(
            TagClip::copy(&rows(&e, &source(), 1000), |_, _| false),
            None
        );
    }

    #[test]
    fn values_with_tabs_and_line_breaks_stay_on_their_line() {
        let clip = TagClip {
            fields: vec![Some(TagField::Comment), Some(TagField::Genre)],
            values: vec![vec!["a\tb\nc".into(), "Talk".into()]],
        };
        assert_eq!(clip.to_text(), "a b c\tTalk\n");
        assert_eq!(TagClip::parse_values(&clip.to_text()), [["a b c", "Talk"]]);
        // Our own copy is recognized and keeps its exact values.
        assert_eq!(TagClip::for_text("a b c\tTalk", Some(&clip), 0), clip);
    }
}
