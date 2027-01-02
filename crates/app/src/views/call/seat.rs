//! Who sits where in a call, and how each person is.
use std::{
    cell::Cell,
    collections::BTreeMap,
    rc::Rc,
    time::{Duration, Instant},
};

use domain::{ALONE_ASKS_MS, ALONE_MAX_MS, Show, Shows, UserId, WAITS_ASKS_MS, WAITS_MAX_MS};
use voice::{Connection, Film};

use super::{super::chat::Who, glide::Glide, peek::Peek};

/// Between two times that people who speak move to the front of a grid that scrolls.
const STAYS: Duration = Duration::from_secs(5);
/// Alone this long, and Loomis asks whether they are still there; it leaves for them if nobody
/// answers.
const ASKS: Duration = Duration::from_millis(WAITS_ASKS_MS.unsigned_abs());
const LEAVES: Duration = Duration::from_millis(WAITS_MAX_MS.unsigned_abs());

/// The same in the call of two, where there is nobody else to come.
const ASKS_DIRECT: Duration = Duration::from_millis(ALONE_ASKS_MS.unsigned_abs());
const LEAVES_DIRECT: Duration = Duration::from_millis(ALONE_MAX_MS.unsigned_abs());

/// How it goes with someone who is rung into the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Rung {
    pub(super) text: String,
    /// They may still come.
    pub(super) live: bool,
    /// Rung too often: when they may be rung again.
    pub(super) again: Option<String>,
}

/// What has a tile of its own; the shared screens come first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Spot {
    Screen(UserId),
    Person(UserId),
}

impl Spot {
    /// What can be seen there.
    pub(super) const fn film(self) -> Film {
        let (who, show) = match self {
            Self::Screen(who) => (who, Show::Screen),
            Self::Person(who) => (who, Show::Camera),
        };
        Film { who, show }
    }
}

/// A person in the call as a tile shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a sign of its own on the tile"
)]
pub(super) struct Seat {
    pub(super) user: UserId,
    pub(super) who: Who,
    pub(super) me: bool,
    /// How loud they speak, from 1 to 3; 0 while they do not.
    pub(super) speaks: u8,
    pub(super) muted: bool,
    pub(super) deaf: bool,
    /// Who of the moderators did that, by name.
    pub(super) by: Option<String>,
    /// Muted on this computer only.
    pub(super) silenced: bool,
    pub(super) weak: bool,
    /// Whether others can see their screen or camera.
    pub(super) shows: Shows,
    /// Whether their screen has sound.
    pub(super) loud: bool,
    /// What to say in place of the signs: "Connecting".
    pub(super) state: Option<&'static str>,
    /// They are not in the call, but were rung.
    pub(super) rung: Option<Rung>,
}

impl Seat {
    /// All of it, for a screen reader.
    pub(super) fn label(&self) -> String {
        let mut label = self.who.name.clone();
        if self.me {
            label.push_str(" (you)");
        }
        let by = (self.by.as_ref()).map_or_else(String::new, |by| format!(" by {by}"));
        let (deaf, muted) = (format!("sound off{by}"), format!("muted{by}"));
        let signs = [
            (self.deaf, deaf.as_str()),
            (self.muted && !self.deaf, &muted),
            (self.silenced, "muted for you"),
            (self.weak, "bad connection"),
            (self.shows.has(Show::Screen), "shares their screen"),
            (self.shows.has(Show::Camera), "camera on"),
        ];
        let signs = signs.iter().filter(|(on, _)| *on).map(|(_, name)| *name);
        let rung = self.rung.as_ref().map(|rung| rung.text.as_str());
        for part in signs.chain(self.state).chain(rung) {
            label.push_str(", ");
            label.push_str(part);
        }
        label
    }
}

/// How the screen of one call is laid out, as long as the call lasts.
pub(super) struct Screen {
    /// The channel's messages stand beside the people.
    pub(super) chat: bool,
    /// The call of two.
    pub(super) direct: bool,
    /// What fills the room.
    pub(super) large: Option<Spot>,
    /// The shared screens that were there already.
    known: Vec<Spot>,
    /// Whom the small window showed last.
    pub(super) last: Option<UserId>,
    /// The call has the whole screen; the pointer last moved there then.
    pub(super) full: Option<Instant>,
    /// The room for the tiles, as last drawn.
    pub(super) size: Rc<Cell<(f32, f32)>>,
    pub(super) drawn: (f32, f32),
    pub(super) order: Vec<UserId>,
    pub(super) peek: Peek,
    moved: Option<Instant>,
    pub(super) tiles: Glide<Spot, (Spot, Seat)>,
    /// Since when nobody else is there.
    alone: Option<Instant>,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            chat: false,
            direct: false,
            large: None,
            known: Vec::new(),
            last: None,
            full: None,
            size: Rc::default(),
            drawn: (0., 0.),
            order: Vec::new(),
            moved: None,
            peek: Peek::default(),
            tiles: Glide::default(),
            alone: None,
        }
    }
}

impl Screen {
    /// A shared screen has the whole monitor, from edge to edge.
    pub(super) const fn edge(&self) -> bool {
        self.full.is_some() && matches!(self.large, Some(Spot::Screen(_)))
    }

    /// A screen that somebody else begins to share fills the room, unless something does already.
    /// Someone who then wants to see everybody is left in peace.
    pub(super) fn follow(&mut self, screens: &[Spot], me: Option<UserId>) {
        let gone = |large: &Spot| matches!(large, Spot::Screen(_)) && !screens.contains(large);
        if self.large.as_ref().is_some_and(gone) {
            self.large = None;
        }
        let mut new = screens.iter().filter(|screen| !self.known.contains(screen));
        let new = new.find(|&&screen| me.map(Spot::Screen) != Some(screen));
        self.large = self.large.or(new.copied());
        self.known = screens.to_vec();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Alone {
    Fine,
    Ask,
    Leave,
}

impl Screen {
    pub(super) fn new(direct: bool) -> Self {
        Self {
            direct,
            ..Self::default()
        }
    }

    /// Puts who came at the end. In a grid that scrolls and shows `seen` of them, those who speak
    /// come to the front, but not all the time.
    pub(super) fn arrange(
        &mut self,
        people: &[UserId],
        speaking: &BTreeMap<UserId, u8>,
        seen: Option<usize>,
        now: Instant,
    ) {
        self.order.retain(|user| people.contains(user));
        for user in people {
            if !self.order.contains(user) {
                self.order.push(*user);
            }
        }
        if let Some(Spot::Person(large)) = self.large
            && !people.contains(&large)
        {
            self.large = None;
        }
        let rests = self
            .moved
            .is_some_and(|at| now.saturating_duration_since(at) < STAYS);
        let Some(seen) = seen.filter(|_| !rests) else {
            return;
        };
        let hidden = self.order.iter().skip(seen);
        let up: Vec<UserId> = hidden
            .filter(|user| speaking.contains_key(user))
            .copied()
            .collect();
        if up.is_empty() {
            return;
        }
        self.order.retain(|user| !up.contains(user));
        self.order.splice(0..0, up);
        self.moved = Some(now);
    }

    /// `others` are in the call beside this person, or may still come.
    pub(super) fn count(&mut self, others: usize, now: Instant) -> Alone {
        if others > 0 {
            self.alone = None;
            return Alone::Fine;
        }
        self.alone.get_or_insert(now);
        self.forgotten(now)
    }

    /// Whether they have to say that they are still there, as last counted.
    pub(super) fn forgotten(&self, now: Instant) -> Alone {
        let (asks, leaves) = if self.direct {
            (ASKS_DIRECT, LEAVES_DIRECT)
        } else {
            (ASKS, LEAVES)
        };
        match self.alone.map(|since| now.saturating_duration_since(since)) {
            Some(long) if long >= leaves => Alone::Leave,
            Some(long) if long >= asks => Alone::Ask,
            _ => Alone::Fine,
        }
    }

    pub(super) const fn stay(&mut self) {
        self.alone = None;
    }
}

/// How good the way to the call is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Quality {
    Good,
    Weak,
    Bad,
}

impl Quality {
    pub(super) const fn of(way: Connection) -> Self {
        match way {
            Connection {
                delay: 0..150,
                loss: 0..3,
            } => Self::Good,
            Connection {
                delay: 0..300,
                loss: 0..10,
            } => Self::Weak,
            _ => Self::Bad,
        }
    }

    pub(super) const fn bars(self) -> usize {
        match self {
            Self::Good => 3,
            Self::Weak => 2,
            Self::Bad => 1,
        }
    }

    /// In words, with what to try.
    pub(super) fn text(self, way: Connection) -> String {
        let Connection { delay, loss } = way;
        let numbers = format!("{delay} ms there and back, {loss} % lost");
        match self {
            Self::Good => format!("Good connection: {numbers}"),
            Self::Weak => format!(
                "Weak connection: {numbers}. Move closer to the router, or stop large downloads."
            ),
            Self::Bad => {
                format!("Bad connection: {numbers}. Use a cable or another network if you can.")
            }
        }
    }
}

#[cfg(test)]
mod tests;
