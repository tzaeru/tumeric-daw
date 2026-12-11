//! The words the voice knows by heart, each spelled in the notation of [`crate::text`].

use crate::text::Utterance;

macro_rules! words {
    ($($variant:ident $name:literal $notation:literal,)*) => {
        /// What to say: a built-in word, or the custom text given to the synth.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum Word {
            #[default]
            $($variant,)*
            Custom,
        }

        impl Word {
            /// Every built-in word, in display order.
            pub const BUILT_IN: &'static [Word] = &[$(Word::$variant,)*];

            pub fn name(self) -> &'static str {
                match self {
                    $(Word::$variant => $name,)*
                    Word::Custom => "Custom",
                }
            }

            /// The spelling of a built-in word; `None` for the custom text.
            pub fn notation(self) -> Option<&'static str> {
                match self {
                    $(Word::$variant => Some($notation),)*
                    Word::Custom => None,
                }
            }
        }
    };
}

words! {
    Oi "Oi" "oi!",
    Hi "Hi" "hai",
    Hey "Hey" "hei!",
    Hello "Hello" "h@lOu",
    Yo "Yo" "jou",
    Oh "Oh" "ou",
    OhAsking "Oh?" "ou?",
    Ooh "Ooh" "uu~",
    Ah "Ah" "aa",
    Aha "Aha" "aHAA!",
    Hmm "Hmm" "hmmm",
    HmAsking "Hm?" "hm?",
    Humm "Humm" "h@mmm",
    Mm "Mm" "mmm",
    MmHm "Mm-hm" "m-HM,",
    UhHuh "Uh-huh" "@-H@,",
    UhOh "Uh-oh" "@'ou.",
    Huh "Huh?" "h@?",
    Eh "Eh?" "e?",
    Uh "Uh…" "@@…",
    Um "Um…" "@mm…",
    Ha "Ha!" "ha!",
    HaHa "Ha ha" "ha-ha-ha",
    Heh "Heh" "heh",
    Wow "Wow" "wau!",
    Whoa "Whoa" "wou.",
    Yay "Yay" "jei!",
    Yeah "Yeah" "jeä",
    Nah "Nah" "naa",
    Ow "Ow" "au!",
    Oops "Oops" "ups!",
    Psst "Psst" "pssst",
    Shh "Shh" "shhh",
    Brr "Brr" "brrr",
    Zzz "Zzz" "zzzz…",
    Hmph "Hmph" "hmf!",
    Moi "Moi" "moi!",
    Moikka "Moikka" "moikka",
    Terve "Terve" "terve",
    NoNiin "No niin" "no-niin.",
    Oho "Oho" "oHO!",
    Jaa "Jaa" "jaa",
    Joo "Joo" "joo",
    Noh "Noh" "noh",
    Oeoe "Öö…" "ööö…",
    Aeh "Äh" "äh!",
    Hui "Hui" "hui!",
    Voi "Voi" "voi…",
    Ai "Ai" "ai!",
    Aijaa "Aijaa" "aijaa",
    Niin "Niin" "niin",
    Hyi "Hyi" "hyi!",
    Hups "Hups" "hups!",
    Jaha "Jaha" "jaHA",
    Mitae "Mitä?" "mitä?",
}

impl Word {
    /// What a built-in word says; nothing for the custom text.
    pub fn utterance(self) -> Utterance {
        self.notation().map(Utterance::parse).unwrap_or_default()
    }
}
