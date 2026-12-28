//! The steps of the walk through the interface: what each opens, points at, suggests and asks.
//! Notes are kept by a step's `id` and a question's text.

use crate::studio::Studio;
use crate::views::{Area, BottomTab};
use song::TrackId;

pub struct Step {
    pub id: &'static str,
    pub title: &'static str,
    /// What this part is for.
    pub about: &'static str,
    /// Things to do, in order.
    pub tries: &'static [&'static str],
    pub questions: &'static [&'static str],
    pub example: Example,
    /// Selects what the step is about, once the example is open.
    pub prepare: fn(&mut Studio),
    /// The part of the window to point at.
    pub area: Option<Area>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Example {
    /// What Music Maker starts with: a track with an empty pattern.
    New,
    /// A song of the `examples` folder, by its file name without the extension.
    Song(&'static str),
}

const SIMPLE: Example = Example::Song("simple-example");
const DUCKING: Example = Example::Song("ducking-example");
const WIRING: Example = Example::Song("wiring-example");
const COMPLEX: Example = Example::Song("complex-example");

pub const STEPS: &[Step] = &[
    Step {
        id: "first-look",
        title: "First look",
        about: "This is what Music Maker opens with: one track and an empty pattern.",
        tries: &[
            "Before clicking anything, look around for ten seconds.",
            "Then get one sound out of it, any way you like.",
            "Draw a few notes and play them.",
        ],
        questions: &[
            "What did you look at first, and what did you want to click?",
            "Was anything in the way of the first sound?",
            "Is there anything on the screen you would rather not see at the start?",
        ],
        example: Example::New,
        prepare: |_| {},
        area: None,
    },
    Step {
        id: "transport",
        title: "Play, loop and tempo",
        about: "The bar at the top starts and stops the song and says how it plays. A small \
                example song is open.",
        tries: &[
            "Play the song, stop it and go back to the start.",
            "Switch between Song and Pattern while it plays.",
            "Turn Loop off and on, and change the tempo.",
            "Turn the monitor volume down and up.",
        ],
        questions: &[
            "Is it clear what Song and Pattern do?",
            "Which of these controls do you never use?",
            "Is anything you reach for often missing from the bar?",
        ],
        example: SIMPLE,
        prepare: |_| {},
        area: Some(Area::Transport),
    },
    Step {
        id: "tracks",
        title: "A track and its instrument",
        about: "The panel on the left is the selected track: its level, its instrument and its \
                effects. Its instrument is remembered when you try another.",
        tries: &[
            "While the song plays, pick another instrument from the Source menu.",
            "Change its preset, then go back to Tumeric Sub.",
            "Return to the other one: it should be as you left it.",
            "Add a track of your own, and rename it.",
        ],
        questions: &[
            "Is trying out instruments quick enough?",
            "Is it clear that the earlier instruments are kept?",
            "Would you rather see all tracks' instruments at once?",
        ],
        example: SIMPLE,
        prepare: |studio| select_track(studio, "Melody"),
        area: Some(Area::Tracks),
    },
    Step {
        id: "effects",
        title: "Effects on a track",
        about: "Effects run from top to bottom, below the instrument. The Bass has four.",
        tries: &[
            "Add an effect and hear what it does.",
            "Drag it to another place in the chain, and onto another track.",
            "Switch effects off and on, one at a time and all at once.",
            "Remove one, and undo that.",
        ],
        questions: &[
            "Did you find how to reorder them without help?",
            "Is it easy to tell what an effect changes in the sound?",
            "Is the list of effects easy to pick from?",
        ],
        example: COMPLEX,
        prepare: |studio| select_track(studio, "Bass"),
        area: Some(Area::Tracks),
    },
    Step {
        id: "plugin-window",
        title: "A plugin's own window",
        about: "Every plugin has a window of its own, with its presets. The size menu at its top \
                right makes it larger or smaller, and is remembered.",
        tries: &[
            "Open Tumeric Sub with Edit.",
            "Step through a few presets while the song plays.",
            "Set a size that suits your screen, close the window and open it again.",
            "Save a preset of your own.",
        ],
        questions: &[
            "Which size did you settle on, and is the text sharp?",
            "Are the presets quick to browse?",
            "Which plugin's window do you like least, and why?",
        ],
        example: SIMPLE,
        prepare: |studio| select_track(studio, "Melody"),
        area: Some(Area::Tracks),
    },
    Step {
        id: "plugin-panel",
        title: "The parameter list",
        about: "The panel on the right lists every parameter of the selected plugin, for quick \
                changes and for automation.",
        tries: &[
            "Find the Cutoff by typing in the search field.",
            "Drag it while the song plays, then double-click to reset it.",
            "Click another plugin of the track to list that one's parameters.",
        ],
        questions: &[
            "Do you use this panel, or only the plugins' own windows?",
            "Should it be there all the time?",
        ],
        example: SIMPLE,
        prepare: |studio| select_track(studio, "Melody"),
        area: Some(Area::Plugin),
    },
    Step {
        id: "arrangement",
        title: "The arrangement",
        about: "Every track is a row, and every block is a pattern playing there. A longer \
                example is open.",
        tries: &[
            "Move a block, repeat it by dragging its right edge, and remove it.",
            "Double-click an empty spot to start a new pattern.",
            "Mute and solo a few tracks while it plays.",
            "Zoom in and out, and scroll to the end.",
            "Drag the loop over a part you want to hear again.",
        ],
        questions: &[
            "Can you see what the song does without playing it?",
            "Did moving and repeating blocks do what you expected?",
            "Are the rows too high, too low or right?",
        ],
        example: COMPLEX,
        prepare: |_| {},
        area: Some(Area::Arrangement),
    },
    Step {
        id: "piano-roll",
        title: "Drawing notes",
        about: "The lower half edits the pattern of the selected block. The tune of the small \
                example is open.",
        tries: &[
            "Draw notes, move them, make one longer and erase another.",
            "Select several with Shift and drag, copy and paste them.",
            "Change the grid to triplets or a finer step.",
            "Right-click an empty spot and insert a chord.",
        ],
        questions: &[
            "Did a click ever do something you did not want?",
            "Is the grid easy to read: beats, bars, black keys?",
            "What do you do most here, and is that the quickest thing to do?",
        ],
        example: SIMPLE,
        prepare: |studio| select_track(studio, "Melody"),
        area: Some(Area::Editor),
    },
    Step {
        id: "lanes",
        title: "Velocity, timing and automation",
        about: "Lanes under the notes hold what changes over time: how hard notes are played, \
                when they start, and any parameter of a plugin.",
        tries: &[
            "Change the velocity of some notes.",
            "Add a lane for a parameter: right-click it in the panel on the right.",
            "Draw a curve in the lane and listen to it.",
        ],
        questions: &[
            "Would you have found how to automate a parameter on your own?",
            "Is there enough room for the lanes?",
        ],
        example: COMPLEX,
        prepare: |studio| select_track(studio, "Bass"),
        area: Some(Area::Editor),
    },
    Step {
        id: "playing",
        title: "Playing and recording",
        about: "The computer keyboard plays the selected track (Z to M, and Q to P above it), and \
                so does a MIDI keyboard. Click the main window first, so that it has the keys.",
        tries: &[
            "Play along with the drums.",
            "Press Rec, then Play, and record a few bars.",
            "Undo the take and record another.",
            "If you have a MIDI keyboard, unplug it and plug it in again.",
        ],
        questions: &[
            "Is it clear when you are recording, and into what?",
            "Does it feel immediate, or late?",
            "What would you need to use this on a stage?",
        ],
        example: SIMPLE,
        prepare: |studio| select_track(studio, "Melody"),
        area: Some(Area::Transport),
    },
    Step {
        id: "sidechain",
        title: "One track shaping another",
        about: "In this example the Bass gets quieter on every Kick: its Ducker listens to the \
                Kick's track.",
        tries: &[
            "Find where the Bass says that it listens to the Kick.",
            "Make the Pad listen to the Bass instead.",
            "Mute the Kick and hear what still happens.",
        ],
        questions: &[
            "Is it clear which track listens to which?",
            "Is the word sidechain helping or in the way?",
        ],
        example: DUCKING,
        prepare: |studio| select_track(studio, "Bass"),
        area: Some(Area::Tracks),
    },
    Step {
        id: "wiring",
        title: "Wiring tracks together",
        about: "The Wiring tab shows every track as a box, and what goes where as cables: sound \
                (thick), sends and sidechains (thin) and notes (dashed). Tracks can share the \
                effects of a bus, and one track's notes can play the instruments of others.",
        tries: &[
            "Play it: one scale plays the Bass and the Pad, and both go through a bus.",
            "Drag a cable off its socket and let it go, then undo that.",
            "Add a bus of your own, put an effect on it, and plug a track's out into it.",
            "Add a notes track, plug it into two instruments and play some keys.",
        ],
        questions: &[
            "Could you build the setup you had in mind?",
            "Is it clear which cable is which?",
            "Is the tab the right place, or would you rather have this as a view of its own?",
            "What would you want to wire that you cannot?",
        ],
        example: WIRING,
        prepare: |studio| studio.views.bottom = BottomTab::Wiring,
        area: Some(Area::Editor),
    },
    Step {
        id: "master",
        title: "The master bus and the mix",
        about: "All tracks end up in the master bus, which has effects and a level of its own.",
        tries: &[
            "Balance the tracks with their volumes.",
            "Select the Master row and switch its effects off and on.",
            "Watch the meters: does anything clip?",
        ],
        questions: &[
            "Is it easy enough to mix like this, or do you miss a mixer?",
            "Are the meters readable?",
        ],
        example: COMPLEX,
        prepare: |studio| studio.select_master(),
        area: Some(Area::Arrangement),
    },
    Step {
        id: "bench",
        title: "The effect bench",
        about: "The bench compares the sound before and after a track's effects.",
        tries: &[
            "Play, and look at the two curves.",
            "Switch the effects off and on with Ctrl+B.",
            "Open another track with a stronger effect.",
        ],
        questions: &[
            "Do you use this, and for what?",
            "Should it be out of the way until asked for?",
        ],
        example: COMPLEX,
        prepare: |studio| {
            select_track(studio, "Bass");
            studio.views.bottom = BottomTab::Bench;
        },
        area: Some(Area::Editor),
    },
    Step {
        id: "files",
        title: "Saving and exporting",
        about: "Songs are saved as files of their own, and exported as WAV, Ogg Vorbis or MP3. \
                What is open now is a copy, so nothing here changes the examples.",
        tries: &[
            "Save the song somewhere under a name of your own.",
            "Export it as Ogg Vorbis with its loop.",
            "Open your song again from File > Recent.",
        ],
        questions: &[
            "Is the file chooser good enough?",
            "Were the export's choices clear?",
        ],
        example: SIMPLE,
        prepare: |_| {},
        area: Some(Area::Menu),
    },
    Step {
        id: "overall",
        title: "All in all",
        about: "The last one: anything about the whole.",
        tries: &["Do something you would really do, for a few minutes."],
        questions: &[
            "What slows you down the most?",
            "What is ugly?",
            "What is missing?",
            "What would you throw out?",
        ],
        example: SIMPLE,
        prepare: |_| {},
        area: None,
    },
];

/// Shows the track called `name` with the pattern of its first clip.
fn select_track(studio: &mut Studio, name: &str) {
    let found = studio.song().tracks.iter().find(|t| t.name == name);
    let Some(track) = found.map(|t| t.id) else {
        return;
    };
    studio.select_track(track);
    if let Some(pattern) = first_pattern(studio, track) {
        studio.select_pattern(track, pattern);
    }
}

fn first_pattern(studio: &Studio, track: TrackId) -> Option<song::PatternId> {
    let clips = studio.song().arrangement.iter();
    clips
        .filter(|clip| clip.track == track)
        .min_by_key(|clip| clip.start)
        .map(|clip| clip.pattern)
}
