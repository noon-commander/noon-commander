//! The dialog of F5, F6, Shift+F5, and of the links (`f s`, `f v`, `f l`): one for copying,
//! moving, and linking, with the same field, whose words alone tell them apart. Preserve
//! attributes, which links have no use for, applies to a move that copies, between file systems,
//! as to a copy.

use noc_ops::LinkKind;

use super::dialog::{Dialog, Requirement};
use super::keymap::Action;
use crate::i18n::fl;

/// The check box of attributes.
const PRESERVE: usize = 0;

/// Whether a transfer copies, moves, or makes links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Copy,
    Move,
    Symlink,
    RelativeSymlink,
    HardLink,
}

impl Kind {
    /// What `action` asks for, if it asks for one: F5, F6, `f s`, `f v`, or `f l`.
    pub(crate) fn of(action: Action) -> Option<Self> {
        match action {
            Action::Copy => Some(Kind::Copy),
            Action::Move => Some(Kind::Move),
            Action::Symlink => Some(Kind::Symlink),
            Action::RelativeSymlink => Some(Kind::RelativeSymlink),
            Action::HardLink => Some(Kind::HardLink),
            _ => None,
        }
    }

    /// How the Fluent messages select it.
    fn arg(self) -> &'static str {
        match self {
            Kind::Copy => "copy",
            Kind::Move => "move",
            Kind::Symlink => "symlink",
            Kind::RelativeSymlink => "relative-symlink",
            Kind::HardLink => "hard-link",
        }
    }

    /// The links it makes, if it makes links.
    pub(crate) fn link(self) -> Option<LinkKind> {
        match self {
            Kind::Copy | Kind::Move => None,
            Kind::Symlink => Some(LinkKind::Symlink),
            Kind::RelativeSymlink => Some(LinkKind::RelativeSymlink),
            Kind::HardLink => Some(LinkKind::HardLink),
        }
    }

    /// The title of its dialog, and of the window of its job.
    pub(crate) fn title(self) -> String {
        fl!("transfer-title", kind = self.arg())
    }

    /// Above the entry its job works on.
    pub(crate) fn working(self) -> String {
        fl!("transfer-working", kind = self.arg())
    }

    /// What cannot be done, over the target and why it cannot start.
    pub(crate) fn error(self) -> String {
        fl!("transfer-error", kind = self.arg())
    }

    fn prompt(self, sources: &Sources) -> String {
        match sources {
            Sources::One(name) => fl!("transfer-one", kind = self.arg(), name = name.as_str()),
            Sources::Many { files, dirs } => {
                fl!(
                    "transfer-many",
                    kind = self.arg(),
                    files = files,
                    dirs = dirs
                )
            }
        }
    }
}

/// What the prompt names: an entry, its `&` doubled, or how many files and directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sources {
    One(String),
    Many { files: usize, dirs: usize },
}

/// The dialog for `kind` of `sources`, its field open with a text and the cursor before its
/// character of that number, attributes preserved if `preserve`, where they apply.
pub(crate) fn dialog(
    kind: Kind,
    sources: &Sources,
    (text, cursor): (&str, usize),
    preserve: bool,
) -> Dialog {
    let checks = match kind.link() {
        Some(_) => Vec::new(),
        None => vec![(fl!("transfer-preserve"), preserve)],
    };
    Dialog::form(&kind.title(), &kind.prompt(sources), text, &checks)
        .with_requirement(Requirement::NonEmpty)
        .with_completion()
        .with_cursor(cursor)
}

/// Whether the dialog preserves attributes.
pub(crate) fn preserve(dialog: &Dialog) -> bool {
    dialog.checked(PRESERVE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_texts_follow_the_kind() {
        let many = Sources::Many { files: 2, dirs: 1 };
        assert_eq!(
            Kind::Move.prompt(&many),
            "&Move 2 files and 1 directory to:"
        );
        assert_eq!(Kind::Copy.title(), "Copy");
        assert_eq!(Kind::Move.working(), "Moving");
        assert_eq!(Kind::Copy.error(), "Cannot copy to");
        assert_eq!(Kind::Move.error(), "Cannot move to");
        let one = Sources::One("notes".to_owned());
        assert_eq!(
            Kind::RelativeSymlink.prompt(&one),
            "&Relative symlink to \"notes\" at:"
        );
        assert_eq!(
            Kind::Symlink.prompt(&many),
            "&Symlinks to 2 files and 1 directory at:"
        );
        assert_eq!(Kind::HardLink.title(), "Hard link");
        assert_eq!(Kind::Symlink.working(), "Linking");
        assert_eq!(Kind::HardLink.error(), "Cannot make a hard link at");
    }
}
