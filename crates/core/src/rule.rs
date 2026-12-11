//! The rule ids the planner and lint can emit. `citesync rules` publishes the ids from
//! docs/rules.md, and each one here must have a section there.

use serde::{Serialize, Serializer};
use std::fmt;

macro_rules! rules {
    ($($variant:ident => $id:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Rule {
            $($variant,)*
        }

        impl Rule {
            pub const ALL: &[Self] = &[$(Self::$variant,)*];

            #[must_use]
            pub const fn id(self) -> &'static str {
                match self {
                    $(Self::$variant => $id,)*
                }
            }
        }
    };
}

rules! {
    MetadataOmitted => "metadata-omitted",
    NameMismatch => "name-mismatch",
    VersionMismatch => "version-mismatch",
    AuthorMismatch => "author-mismatch",
    ContributorMismatch => "contributor-mismatch",
    LicenseMismatch => "license-mismatch",
    DoiMismatch => "doi-mismatch",
    SwhidMismatch => "swhid-mismatch",
    RepositoryMismatch => "repository-mismatch",
    DescriptionMismatch => "description-mismatch",
    KeywordsMismatch => "keywords-mismatch",
    DateMismatch => "date-mismatch",
    ContextNotCodemeta => "context-not-codemeta",
    ContextPrefixMismatch => "context-prefix-mismatch",
    RoleDangling => "role-dangling",
    UnknownTerm => "unknown-term",
    ForeignTerm => "foreign-term",
    WrongType => "wrong-type",
    TextNotObject => "text-not-object",
    ExportStale => "export-stale",
    Unreadable => "unreadable",
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

impl Serialize for Rule {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.id())
    }
}
