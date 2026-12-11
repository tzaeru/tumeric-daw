use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u32);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

id_type!(
    /// Stable track identity. Unique within a song; survives reordering.
    TrackId
);
id_type!(
    /// Stable pattern identity. Unique within its track.
    PatternId
);
id_type!(
    /// Stable plugin slot identity. Unique within the whole song, so automation can target
    /// a slot without naming its track.
    SlotId
);
