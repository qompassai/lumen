//! modes — the VTuber mode layer (VTuber grill item 10,
//! lumen leg, clean-room).
//!
//! The mechanism is re-derived from documented behaviour
//! only (ITEM10-DESIGN.md): a streamer's spoken output is
//! organised by *modes* that feed one bounded, prioritised
//! speak queue — comment mode answers chat and keeps
//! talking when chat goes quiet, game-commentary mode
//! describes the latest captured frame on a cadence, and
//! slide mode narrates a deck strictly in order. Spoken
//! text carries inline emotion tags; this module also
//! carries the crosswalk between the aituber tag dialect
//! (`[happy]`, `[sad]`, …) and item 5's `[EMOTION:…]`
//! dialect, at tag level and at text level.
//!
//! Licence line: aituber-kit ships a CUSTOM licence (dual
//! Non-Commercial / paid Commercial) that bars commercial
//! use of its code. This is a mechanism-only clean-room
//! take: mode shapes, contracts and the tag crosswalk are
//! re-derived from the repo's documented behaviour. No
//! aituber-kit code, assets, or sample content is in this
//! tree.
//!
//! # Shape
//!
//! The modes own no queue and no clock. Each mode method
//! takes the caller's [`SpeakQueue`] and, where time
//! matters, an explicit `now_ms` — mode time is whatever
//! the host says it is, never a wall clock. A mode turns
//! its inputs into [`Utterance`]s on the queue; the host
//! drains the queue into its own speech/turn surface
//! (here: the avatar driver's backends are the driven
//! surface; a TTS drain is a host wiring behind the
//! traits below, not part of this module).
//!
//! # Failure shape
//!
//! Every refusal is named and contained: a line carrying
//! an unknown tag is refused by name and never spoken
//! ([`ModeEvent::LineRefused`]); a vision failure is a
//! named, counted event and the mode continues
//! ([`ModeEvent::VisionFailed`]); a malformed deck is
//! refused at load ([`DeckError`]). Nothing here panics
//! and nothing grows unbounded — the queue is bounded and
//! drops by count, never by surprise.

use std::fmt;

// ---------------------------------------------------------------------
// Emotion tags: the aituber dialect and item 5's EMOTION set
// ---------------------------------------------------------------------

/// One tag of the aituber spoken-text dialect. The closed
/// set is the six tags of record; each selects a model
/// expression and a motion group of the matching name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AituberTag {
    Neutral,
    Happy,
    Sad,
    Angry,
    Relaxed,
    Surprised,
}

/// The motion group shown after a conversation completes.
pub const IDLE_MOTION_GROUP: &str = "Idle";

impl AituberTag {
    /// All six tags, in dialect order.
    pub const ALL: [AituberTag; 6] = [
        AituberTag::Neutral,
        AituberTag::Happy,
        AituberTag::Sad,
        AituberTag::Angry,
        AituberTag::Relaxed,
        AituberTag::Surprised,
    ];

    /// The tag's dialect name, as written inside `[...]`.
    pub fn name(self) -> &'static str {
        match self {
            AituberTag::Neutral => "neutral",
            AituberTag::Happy => "happy",
            AituberTag::Sad => "sad",
            AituberTag::Angry => "angry",
            AituberTag::Relaxed => "relaxed",
            AituberTag::Surprised => "surprised",
        }
    }

    /// Parse a dialect name; `None` for anything outside
    /// the closed set.
    pub fn from_name(name: &str) -> Option<AituberTag> {
        AituberTag::ALL.into_iter().find(|tag| tag.name() == name)
    }

    /// The model expression this tag selects (the tag name
    /// itself, per the documented behaviour).
    pub fn expression(self) -> &'static str {
        self.name()
    }

    /// The motion group this tag selects (the capitalised
    /// tag name).
    pub fn motion_group(self) -> &'static str {
        match self {
            AituberTag::Neutral => "Neutral",
            AituberTag::Happy => "Happy",
            AituberTag::Sad => "Sad",
            AituberTag::Angry => "Angry",
            AituberTag::Relaxed => "Relaxed",
            AituberTag::Surprised => "Surprised",
        }
    }
}

/// One face of item 5's `[EMOTION:…]` dialect: an emoji
/// tag, or the protocol neutral state, which carries no
/// emoji. The `(expression, motion_group)` pair is item
/// 5's map of record (ITEM5-SPEC.json `emotion_map`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmotionFace {
    /// The emoji tag; `None` is the protocol neutral state.
    pub emoji: Option<char>,
    /// The expression name item 5 assigns the tag.
    pub expression: &'static str,
    /// The motion group item 5 assigns the tag.
    pub motion_group: &'static str,
}

impl EmotionFace {
    /// The protocol neutral state: expression `neutral`,
    /// motion group `Talking`, no emoji.
    pub const NEUTRAL: EmotionFace = EmotionFace {
        emoji: None,
        expression: "neutral",
        motion_group: "Talking",
    };
}

/// Item 5's closed EMOTION set: 17 emoji tags with their
/// (expression, motion_group) pairs, carried as constants
/// of record from ITEM5-SPEC.json.
pub const EMOTION_MAP: [(char, &str, &str); 17] = [
    ('😊', "happy", "Happy"),
    ('🤩', "excited_star", "Excited"),
    ('😎', "cool", "Confident"),
    ('😏', "smug", "Confident"),
    ('💪', "determined", "Confident"),
    ('😳', "embarrassed", "Nervous"),
    ('😲', "shocked", "Surprised"),
    ('🤔', "thinking", "Thinking"),
    ('👀', "suspicious", "Thinking"),
    ('😤', "frustrated", "Angry"),
    ('😢', "sad", "Sad"),
    ('😅', "awkward", "Nervous"),
    ('🙄', "dismissive", "Annoyed"),
    ('💕', "adoring", "Happy"),
    ('😂', "laughing", "Happy"),
    ('🔥', "passionate", "Excited"),
    ('✨', "sparkle", "Happy"),
];

/// The face item 5 assigns an emoji tag; `None` if the
/// emoji is outside the closed set.
pub fn emotion_face(emoji: char) -> Option<EmotionFace> {
    EMOTION_MAP
        .iter()
        .find(|(e, _, _)| *e == emoji)
        .map(|(e, expression, motion_group)| EmotionFace {
            emoji: Some(*e),
            expression,
            motion_group,
        })
}

/// A crosswalk refusal, named. `NoCounterpart` is a tag
/// that exists in its own dialect but has no pair in the
/// other; `UnknownTag` is a tag-shaped token in neither
/// dialect's set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrosswalkError {
    /// The tag is real but unpaired across the dialects.
    NoCounterpart,
    /// The token is in neither dialect's closed set.
    UnknownTag(String),
}

impl fmt::Display for CrosswalkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CrosswalkError::NoCounterpart => {
                write!(f, "no counterpart in the other dialect")
            }
            CrosswalkError::UnknownTag(token) => {
                write!(f, "unknown emotion tag: {token}")
            }
        }
    }
}

impl std::error::Error for CrosswalkError {}

/// The aituber → EMOTION half of the crosswalk. Total:
/// every aituber tag has a face. The pairs are fixed by
/// the design of record — `relaxed ↔ 😎` is the one
/// affinity pair (no group match in the closed set;
/// `cool` is the only low-arousal composed expression
/// item 5 carries), named there so it is not re-decided.
pub fn aituber_to_emotion(tag: AituberTag) -> EmotionFace {
    match tag {
        AituberTag::Neutral => EmotionFace::NEUTRAL,
        AituberTag::Happy => emotion_face('😊').expect("paired emoji is in the map"),
        AituberTag::Sad => emotion_face('😢').expect("paired emoji is in the map"),
        AituberTag::Angry => emotion_face('😤').expect("paired emoji is in the map"),
        AituberTag::Relaxed => emotion_face('😎').expect("paired emoji is in the map"),
        AituberTag::Surprised => emotion_face('😲').expect("paired emoji is in the map"),
    }
}

/// The EMOTION → aituber half of the crosswalk. The five
/// paired emoji map back; the other twelve tags of the
/// closed set refuse [`CrosswalkError::NoCounterpart`];
/// an emoji outside the set refuses
/// [`CrosswalkError::UnknownTag`].
pub fn emotion_to_aituber(emoji: char) -> Result<AituberTag, CrosswalkError> {
    match emoji {
        '😊' => Ok(AituberTag::Happy),
        '😢' => Ok(AituberTag::Sad),
        '😤' => Ok(AituberTag::Angry),
        '😲' => Ok(AituberTag::Surprised),
        '😎' => Ok(AituberTag::Relaxed),
        other => {
            if emotion_face(other).is_some() {
                Err(CrosswalkError::NoCounterpart)
            } else {
                Err(CrosswalkError::UnknownTag(other.to_string()))
            }
        }
    }
}

// ---------------------------------------------------------------------
// Text level: parse, translate, render
// ---------------------------------------------------------------------

/// A line parsed out of one dialect: the clean text (tags
/// removed) and the markers found in it, each at its
/// character offset in the clean text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLine<F> {
    /// The text with every recognised tag removed.
    pub clean: String,
    /// `(clean-text character offset, face)` pairs, in
    /// text order.
    pub markers: Vec<(usize, F)>,
}

/// A bracketed token is tag-shaped when it is non-empty
/// and carries no whitespace or ASCII punctuation other
/// than `:` — letters, digits, `:` and non-ASCII (the
/// emoji) only. A tag-shaped token outside a dialect's
/// set is a named refusal; anything else in brackets is
/// ordinary text and passes through untouched.
fn is_tag_shaped(content: &str) -> bool {
    !content.is_empty()
        && content
            .chars()
            .all(|c| c.is_alphanumeric() || c == ':' || !c.is_ascii())
}

/// Split a line into clean text and the raw contents of
/// its tag-shaped bracketed tokens, in order.
fn scan_tokens(text: &str) -> (String, Vec<(usize, String)>) {
    let chars: Vec<char> = text.chars().collect();
    let mut clean = String::new();
    let mut clean_len = 0usize;
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            let close = (i + 1..chars.len()).find(|&j| chars[j] == ']');
            if let Some(j) = close {
                let content: String = chars[i + 1..j].iter().collect();
                if is_tag_shaped(&content) {
                    tokens.push((clean_len, content));
                    i = j + 1;
                    continue;
                }
            }
        }
        clean.push(chars[i]);
        clean_len += 1;
        i += 1;
    }
    (clean, tokens)
}

/// Parse a line of the aituber dialect. A tag-shaped
/// token that is not one of the six tags refuses
/// [`CrosswalkError::UnknownTag`].
pub fn parse_aituber(text: &str) -> Result<ParsedLine<AituberTag>, CrosswalkError> {
    let (clean, tokens) = scan_tokens(text);
    let mut markers = Vec::with_capacity(tokens.len());
    for (offset, content) in tokens {
        match AituberTag::from_name(&content) {
            Some(tag) => markers.push((offset, tag)),
            None => return Err(CrosswalkError::UnknownTag(content)),
        }
    }
    Ok(ParsedLine { clean, markers })
}

/// Parse a line of the EMOTION dialect, under item 5's
/// extraction semantics: an empty `[EMOTION:]` value is
/// skipped, not recorded. A tag-shaped token that is not
/// an `[EMOTION:…]` marker, or whose value is not exactly
/// one emoji of the closed set, refuses
/// [`CrosswalkError::UnknownTag`].
pub fn parse_emotion(text: &str) -> Result<ParsedLine<EmotionFace>, CrosswalkError> {
    let (clean, tokens) = scan_tokens(text);
    let mut markers = Vec::with_capacity(tokens.len());
    for (offset, content) in tokens {
        if content == "EMOTION:" {
            continue;
        }
        let value = content
            .strip_prefix("EMOTION:")
            .ok_or_else(|| CrosswalkError::UnknownTag(content.clone()))?;
        let mut value_chars = value.chars();
        let emoji = value_chars.next();
        match (emoji, value_chars.next()) {
            (Some(e), None) => match emotion_face(e) {
                Some(face) => markers.push((offset, face)),
                None => return Err(CrosswalkError::UnknownTag(content)),
            },
            _ => return Err(CrosswalkError::UnknownTag(content)),
        }
    }
    Ok(ParsedLine { clean, markers })
}

/// Translate a line from the aituber dialect to the
/// EMOTION dialect. Clean text and marker offsets are
/// preserved exactly.
pub fn translate_aituber_to_emotion(text: &str) -> Result<ParsedLine<EmotionFace>, CrosswalkError> {
    let parsed = parse_aituber(text)?;
    Ok(ParsedLine {
        clean: parsed.clean,
        markers: parsed
            .markers
            .into_iter()
            .map(|(offset, tag)| (offset, aituber_to_emotion(tag)))
            .collect(),
    })
}

/// Translate a line from the EMOTION dialect to the
/// aituber dialect. Clean text and marker offsets are
/// preserved exactly; a marker whose emoji has no
/// aituber pair refuses [`CrosswalkError::NoCounterpart`]
/// and nothing is translated.
pub fn translate_emotion_to_aituber(text: &str) -> Result<ParsedLine<AituberTag>, CrosswalkError> {
    let parsed = parse_emotion(text)?;
    let mut markers = Vec::with_capacity(parsed.markers.len());
    for (offset, face) in parsed.markers {
        let tag = match face.emoji {
            None => AituberTag::Neutral,
            Some(emoji) => emotion_to_aituber(emoji)?,
        };
        markers.push((offset, tag));
    }
    Ok(ParsedLine {
        clean: parsed.clean,
        markers,
    })
}

/// Render a parsed EMOTION line back to dialect text:
/// each emoji marker is written as `[EMOTION:…]` at its
/// offset; the protocol neutral state writes nothing (it
/// is the state, not a marker).
pub fn render_emotion(line: &ParsedLine<EmotionFace>) -> String {
    render(&line.clean, &line.markers, |face| match face.emoji {
        Some(emoji) => format!("[EMOTION:{emoji}]"),
        None => String::new(),
    })
}

/// Render a parsed aituber line back to dialect text.
pub fn render_aituber(line: &ParsedLine<AituberTag>) -> String {
    render(&line.clean, &line.markers, |tag| {
        format!("[{}]", tag.name())
    })
}

fn render<F>(clean: &str, markers: &[(usize, F)], write_marker: impl Fn(&F) -> String) -> String {
    let mut out = String::new();
    let mut pending = markers.iter().peekable();
    for (index, ch) in clean.chars().enumerate() {
        while let Some((offset, face)) = pending.peek() {
            if *offset == index {
                out.push_str(&write_marker(face));
                pending.next();
            } else {
                break;
            }
        }
        out.push(ch);
    }
    for (_, face) in pending {
        out.push_str(&write_marker(face));
    }
    out
}

// ---------------------------------------------------------------------
// The speak queue
// ---------------------------------------------------------------------

/// Speak priority: chat replies outrank commentary,
/// which outranks idle continuation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// Idle / continuation lines.
    Low,
    /// Commentary and slide narration.
    Normal,
    /// Chat replies.
    High,
}

/// One line waiting to be spoken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Utterance {
    /// The clean text (tags already parsed out).
    pub text: String,
    /// The line's emotion tag, if it carried one.
    pub emotion: Option<AituberTag>,
    /// Where the line sits in the speak order.
    pub priority: Priority,
}

/// What a [`SpeakQueue::push`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushOutcome {
    /// The utterance was queued.
    Queued,
    /// The queue was full; the oldest lowest-priority
    /// utterance was dropped (and counted) to make room.
    DroppedOldest,
    /// The queue was full of strictly higher priorities;
    /// the incoming utterance was itself the drop
    /// (counted).
    DroppedIncoming,
}

/// The bounded prioritised speak queue every mode feeds.
/// Pop takes the highest priority, FIFO inside a
/// priority. Overflow drops the oldest lowest-priority
/// item and counts the drop — never a panic, never
/// unbounded growth. Capacity 0 clamps to 1.
#[derive(Debug)]
pub struct SpeakQueue {
    capacity: usize,
    items: Vec<Utterance>,
    dropped: usize,
}

impl SpeakQueue {
    /// A queue holding at most `capacity` utterances
    /// (clamped to at least 1).
    pub fn new(capacity: usize) -> SpeakQueue {
        SpeakQueue {
            capacity: capacity.max(1),
            items: Vec::new(),
            dropped: 0,
        }
    }

    /// Queue an utterance, dropping by the overflow rule
    /// when full.
    pub fn push(&mut self, item: Utterance) -> PushOutcome {
        if self.items.len() < self.capacity {
            self.items.push(item);
            return PushOutcome::Queued;
        }
        let lowest = self
            .items
            .iter()
            .map(|u| u.priority)
            .min()
            .expect("a full queue is non-empty");
        if item.priority < lowest {
            self.dropped += 1;
            return PushOutcome::DroppedIncoming;
        }
        let pos = self
            .items
            .iter()
            .position(|u| u.priority == lowest)
            .expect("the lowest priority is present");
        self.items.remove(pos);
        self.dropped += 1;
        self.items.push(item);
        PushOutcome::DroppedOldest
    }

    /// Take the next utterance to speak: highest
    /// priority, FIFO inside a priority.
    pub fn pop(&mut self) -> Option<Utterance> {
        let highest = self.items.iter().map(|u| u.priority).max()?;
        let pos = self
            .items
            .iter()
            .position(|u| u.priority == highest)
            .expect("the highest priority is present");
        Some(self.items.remove(pos))
    }

    /// Utterances currently queued.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether nothing is queued.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Total drops counted since the queue was created.
    pub fn dropped(&self) -> usize {
        self.dropped
    }
}

// ---------------------------------------------------------------------
// Mode events
// ---------------------------------------------------------------------

/// A named thing a mode did that was not an utterance:
/// a state transition, a refusal, a counted failure, a
/// completion. Modes return these; hosts log or surface
/// them as they see fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModeEvent {
    /// Comment mode went Quiet → Active on a chat event.
    BecameActive,
    /// Comment mode went Active → Quiet after
    /// `quiet_after_ms` without a chat event.
    BecameQuiet,
    /// A line (reply, continuation, commentary, or
    /// narration) carried an unknown tag and was refused
    /// by name — never spoken. The mode continues.
    LineRefused {
        /// Why the line was refused.
        reason: CrosswalkError,
    },
    /// A vision commentator failed on a frame. Counted;
    /// the mode continues.
    VisionFailed {
        /// The frame that could not be described.
        frame_id: u64,
        /// Total vision failures so far.
        failures: usize,
    },
    /// Slide mode finished its deck. Emitted exactly
    /// once per deck.
    DeckCompleted,
}

// ---------------------------------------------------------------------
// Comment mode
// ---------------------------------------------------------------------

/// One chat event, the comment mode's whole input
/// contract. No platform connector is built — a host
/// turns its chat source into these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatEvent {
    /// Who sent the message.
    pub author: String,
    /// The message text.
    pub text: String,
    /// When it arrived, in mode time.
    pub at_ms: u64,
}

/// Turns a chat event into reply text (which may carry
/// aituber tags). The host wires its local LLM route;
/// tests plant a fixed responder.
pub trait Responder {
    /// Produce the reply to one chat event.
    fn respond(&mut self, event: &ChatEvent) -> String;
}

/// Supplies a continuation line when chat is quiet. The
/// planted form is canned lines; an AI-generated source
/// is a host wiring behind this seam.
pub trait IdleSource {
    /// The next continuation line, if the source has one.
    fn next_line(&mut self) -> Option<String>;
}

/// Comment mode's named states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentState {
    /// No recent chat; continuation may fire.
    Quiet,
    /// Chat is live.
    Active,
}

/// Comment mode: chat events become High-priority
/// replies; when no chat event has arrived for
/// `quiet_after_ms` and the queue is empty, the idle
/// source supplies a continuation at Low.
pub struct CommentMode<R, I> {
    responder: R,
    idle: I,
    quiet_after_ms: u64,
    last_chat_ms: Option<u64>,
    state: CommentState,
}

impl<R: Responder, I: IdleSource> CommentMode<R, I> {
    /// A comment mode over a responder and an idle
    /// source, going quiet `quiet_after_ms` after the
    /// last chat event.
    pub fn new(responder: R, idle: I, quiet_after_ms: u64) -> CommentMode<R, I> {
        CommentMode {
            responder,
            idle,
            quiet_after_ms,
            last_chat_ms: None,
            state: CommentState::Quiet,
        }
    }

    /// The mode's current state.
    pub fn state(&self) -> CommentState {
        self.state
    }

    /// Handle one chat event: the responder's reply is
    /// parsed and queued at High with its emotion tag. A
    /// reply carrying an unknown tag is refused by name
    /// and never queued. The event counts as chat
    /// activity either way.
    pub fn on_chat(&mut self, queue: &mut SpeakQueue, event: &ChatEvent) -> Vec<ModeEvent> {
        let mut events = Vec::new();
        self.last_chat_ms = Some(event.at_ms);
        if self.state == CommentState::Quiet {
            self.state = CommentState::Active;
            events.push(ModeEvent::BecameActive);
        }
        let reply = self.responder.respond(event);
        match parse_aituber(&reply) {
            Ok(parsed) => {
                queue.push(Utterance {
                    text: parsed.clean,
                    emotion: parsed.markers.first().map(|(_, tag)| *tag),
                    priority: Priority::High,
                });
            }
            Err(reason) => events.push(ModeEvent::LineRefused { reason }),
        }
        events
    }

    /// Advance mode time. If the quiet interval has
    /// elapsed since the last chat event, the mode goes
    /// Quiet; if the queue is also empty, the idle source
    /// supplies one continuation at Low.
    pub fn tick(&mut self, queue: &mut SpeakQueue, now_ms: u64) -> Vec<ModeEvent> {
        let mut events = Vec::new();
        let quiet_elapsed = match self.last_chat_ms {
            None => true,
            Some(last) => now_ms.saturating_sub(last) >= self.quiet_after_ms,
        };
        if quiet_elapsed && self.state == CommentState::Active {
            self.state = CommentState::Quiet;
            events.push(ModeEvent::BecameQuiet);
        }
        if quiet_elapsed
            && queue.is_empty()
            && let Some(line) = self.idle.next_line()
        {
            match parse_aituber(&line) {
                Ok(parsed) => {
                    queue.push(Utterance {
                        text: parsed.clean,
                        emotion: parsed.markers.first().map(|(_, tag)| *tag),
                        priority: Priority::Low,
                    });
                }
                Err(reason) => events.push(ModeEvent::LineRefused { reason }),
            }
        }
        events
    }
}

// ---------------------------------------------------------------------
// Game-commentary mode
// ---------------------------------------------------------------------

/// An opaque captured-frame handle. Pixels belong to the
/// host's capture surface; the mode only ever holds the
/// latest handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    /// The frame's id in the host's capture sequence.
    pub id: u64,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// A hash of the frame's content, host-computed.
    pub content_hash: u64,
}

/// A vision commentator's failure, named by its message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisionError {
    /// What went wrong, in the commentator's words.
    pub message: String,
}

impl VisionError {
    /// A failure with a message.
    pub fn new(message: impl Into<String>) -> VisionError {
        VisionError {
            message: message.into(),
        }
    }
}

impl fmt::Display for VisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "vision failure: {}", self.message)
    }
}

impl std::error::Error for VisionError {}

/// Turns a captured frame into commentary text (which
/// may carry aituber tags). The host wires an
/// estate-local vision model; tests plant one.
pub trait VisionCommentator {
    /// Describe one frame, or fail by name.
    fn describe(&mut self, frame: &Frame) -> Result<String, VisionError>;
}

/// Game-commentary mode: every `interval_ms` of mode
/// time, the latest frame is described into a
/// Normal-priority utterance. A vision failure is a
/// named counted event; the mode continues.
pub struct CommentaryMode<V> {
    commentator: V,
    interval_ms: u64,
    latest_frame: Option<Frame>,
    last_attempt_ms: Option<u64>,
    failures: usize,
}

impl<V: VisionCommentator> CommentaryMode<V> {
    /// A commentary mode over a commentator, describing
    /// on an `interval_ms` cadence.
    pub fn new(commentator: V, interval_ms: u64) -> CommentaryMode<V> {
        CommentaryMode {
            commentator,
            interval_ms,
            latest_frame: None,
            last_attempt_ms: None,
            failures: 0,
        }
    }

    /// Total vision failures counted so far.
    pub fn failures(&self) -> usize {
        self.failures
    }

    /// Offer a freshly captured frame. Only the latest
    /// is ever described.
    pub fn on_frame(&mut self, frame: Frame) {
        self.latest_frame = Some(frame);
    }

    /// Advance mode time. On cadence, the latest frame
    /// (if any) is described and queued at Normal.
    pub fn tick(&mut self, queue: &mut SpeakQueue, now_ms: u64) -> Vec<ModeEvent> {
        let mut events = Vec::new();
        let Some(frame) = self.latest_frame else {
            return events;
        };
        let due = match self.last_attempt_ms {
            None => true,
            Some(last) => now_ms.saturating_sub(last) >= self.interval_ms,
        };
        if !due {
            return events;
        }
        self.last_attempt_ms = Some(now_ms);
        match self.commentator.describe(&frame) {
            Ok(text) => match parse_aituber(&text) {
                Ok(parsed) => {
                    queue.push(Utterance {
                        text: parsed.clean,
                        emotion: parsed.markers.first().map(|(_, tag)| *tag),
                        priority: Priority::Normal,
                    });
                }
                Err(reason) => events.push(ModeEvent::LineRefused { reason }),
            },
            Err(_) => {
                self.failures += 1;
                events.push(ModeEvent::VisionFailed {
                    frame_id: frame.id,
                    failures: self.failures,
                });
            }
        }
        events
    }
}

// ---------------------------------------------------------------------
// Slide mode
// ---------------------------------------------------------------------

/// One slide of a deck: structured fields, not a
/// markdown file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slide {
    /// The slide's title.
    pub title: String,
    /// The slide's body text.
    pub body: String,
    /// Speaker notes; the narration when non-empty.
    pub notes: String,
}

/// A deck refused at load, named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeckError {
    /// The deck has no slides at all.
    EmptyDeck,
    /// A slide whose title, body and notes are all empty
    /// (whitespace-only counts as empty).
    EmptySlide {
        /// The offending slide's index.
        index: usize,
    },
}

impl fmt::Display for DeckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeckError::EmptyDeck => write!(f, "the deck has no slides"),
            DeckError::EmptySlide { index } => {
                write!(f, "slide {index} has an empty title, body and notes")
            }
        }
    }
}

impl std::error::Error for DeckError {}

/// A deck of slides, loaded whole and validated at
/// load: malformed decks are refused by name before any
/// traversal happens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deck {
    slides: Vec<Slide>,
}

impl Deck {
    /// Load and validate a deck.
    pub fn load(slides: Vec<Slide>) -> Result<Deck, DeckError> {
        if slides.is_empty() {
            return Err(DeckError::EmptyDeck);
        }
        for (index, slide) in slides.iter().enumerate() {
            if slide.title.trim().is_empty()
                && slide.body.trim().is_empty()
                && slide.notes.trim().is_empty()
            {
                return Err(DeckError::EmptySlide { index });
            }
        }
        Ok(Deck { slides })
    }

    /// The deck's slide count.
    pub fn len(&self) -> usize {
        self.slides.len()
    }

    /// Whether the deck has no slides (a loaded deck
    /// never does; kept for the type's completeness).
    pub fn is_empty(&self) -> bool {
        self.slides.is_empty()
    }

    fn narration(slide: &Slide) -> String {
        if !slide.notes.trim().is_empty() {
            return slide.notes.clone();
        }
        match (slide.title.trim().is_empty(), slide.body.trim().is_empty()) {
            (false, false) => format!("{}\n{}", slide.title, slide.body),
            (false, true) => slide.title.clone(),
            (true, false) => slide.body.clone(),
            (true, true) => String::new(),
        }
    }
}

/// Slide mode: strictly in-order traversal of a deck.
/// The current slide's narration (notes if non-empty,
/// else title + body) is queued at Normal; `advance()`
/// moves on; after the last slide the mode is Finished
/// and emits [`ModeEvent::DeckCompleted`] exactly once.
pub struct SlideMode {
    deck: Deck,
    current: Option<usize>,
    finished: bool,
    completion_emitted: bool,
}

impl SlideMode {
    /// A slide mode over a loaded deck, not yet begun.
    pub fn new(deck: Deck) -> SlideMode {
        SlideMode {
            deck,
            current: None,
            finished: false,
            completion_emitted: false,
        }
    }

    /// Whether the deck has been fully traversed.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// The current slide's index, once begun.
    pub fn current_index(&self) -> Option<usize> {
        self.current
    }

    /// Begin: queue the first slide's narration.
    /// Beginning twice is a no-op.
    pub fn begin(&mut self, queue: &mut SpeakQueue) -> Vec<ModeEvent> {
        if self.current.is_some() || self.finished {
            return Vec::new();
        }
        self.current = Some(0);
        self.enqueue_current(queue)
    }

    /// Move to the next slide and queue its narration.
    /// Advancing past the last slide finishes the mode
    /// and emits the completion event exactly once;
    /// advancing a finished (or unbegun) mode is a no-op.
    pub fn advance(&mut self, queue: &mut SpeakQueue) -> Vec<ModeEvent> {
        let Some(current) = self.current else {
            return Vec::new();
        };
        if self.finished {
            return Vec::new();
        }
        let next = current + 1;
        if next >= self.deck.len() {
            self.finished = true;
            if self.completion_emitted {
                return Vec::new();
            }
            self.completion_emitted = true;
            return vec![ModeEvent::DeckCompleted];
        }
        self.current = Some(next);
        self.enqueue_current(queue)
    }

    fn enqueue_current(&mut self, queue: &mut SpeakQueue) -> Vec<ModeEvent> {
        let Some(index) = self.current else {
            return Vec::new();
        };
        let text = Deck::narration(&self.deck.slides[index]);
        match parse_aituber(&text) {
            Ok(parsed) => {
                queue.push(Utterance {
                    text: parsed.clean,
                    emotion: parsed.markers.first().map(|(_, tag)| *tag),
                    priority: Priority::Normal,
                });
                Vec::new()
            }
            Err(reason) => vec![ModeEvent::LineRefused { reason }],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- planted doubles -------------------------------------------

    struct EchoResponder;
    impl Responder for EchoResponder {
        fn respond(&mut self, event: &ChatEvent) -> String {
            format!("[happy]thanks, {}!", event.author)
        }
    }

    struct ScriptResponder(Vec<String>);
    impl Responder for ScriptResponder {
        fn respond(&mut self, _event: &ChatEvent) -> String {
            self.0.remove(0)
        }
    }

    struct CannedIdle(Vec<&'static str>);
    impl IdleSource for CannedIdle {
        fn next_line(&mut self) -> Option<String> {
            if self.0.is_empty() {
                None
            } else {
                Some(self.0.remove(0).to_string())
            }
        }
    }

    struct FixedVision;
    impl VisionCommentator for FixedVision {
        fn describe(&mut self, frame: &Frame) -> Result<String, VisionError> {
            Ok(format!("[neutral]frame {} on screen", frame.id))
        }
    }

    struct FailOnFrame(u64);
    impl VisionCommentator for FailOnFrame {
        fn describe(&mut self, frame: &Frame) -> Result<String, VisionError> {
            if frame.id == self.0 {
                Err(VisionError::new("model unavailable"))
            } else {
                Ok(format!("frame {} described", frame.id))
            }
        }
    }

    fn chat(author: &str, at_ms: u64) -> ChatEvent {
        ChatEvent {
            author: author.to_string(),
            text: "hi".to_string(),
            at_ms,
        }
    }

    fn frame(id: u64) -> Frame {
        Frame {
            id,
            width: 640,
            height: 360,
            content_hash: id * 31,
        }
    }

    fn slide(title: &str, body: &str, notes: &str) -> Slide {
        Slide {
            title: title.to_string(),
            body: body.to_string(),
            notes: notes.to_string(),
        }
    }

    // ---- validation -------------------------------------------------

    #[test]
    fn queue_pops_highest_priority_fifo_within() {
        let mut q = SpeakQueue::new(8);
        let mk = |text: &str, priority| Utterance {
            text: text.to_string(),
            emotion: None,
            priority,
        };
        q.push(mk("low", Priority::Low));
        q.push(mk("high-1", Priority::High));
        q.push(mk("normal", Priority::Normal));
        q.push(mk("high-2", Priority::High));
        assert_eq!(q.pop().unwrap().text, "high-1");
        assert_eq!(q.pop().unwrap().text, "high-2");
        assert_eq!(q.pop().unwrap().text, "normal");
        assert_eq!(q.pop().unwrap().text, "low");
        assert!(q.pop().is_none());
    }

    #[test]
    fn comment_session_replies_high_then_quiet_continuation_low() {
        let mut mode = CommentMode::new(
            EchoResponder,
            CannedIdle(vec!["[relaxed]still here, chat"]),
            5_000,
        );
        let mut q = SpeakQueue::new(8);
        let events = mode.on_chat(&mut q, &chat("rin", 1_000));
        assert_eq!(events, vec![ModeEvent::BecameActive]);
        assert_eq!(mode.state(), CommentState::Active);
        let reply = q.pop().unwrap();
        assert_eq!(reply.text, "thanks, rin!");
        assert_eq!(reply.emotion, Some(AituberTag::Happy));
        assert_eq!(reply.priority, Priority::High);
        // Not yet quiet: no continuation.
        assert!(mode.tick(&mut q, 3_000).is_empty());
        assert!(q.is_empty());
        // Quiet elapsed with an empty queue: continuation.
        let events = mode.tick(&mut q, 6_500);
        assert_eq!(events, vec![ModeEvent::BecameQuiet]);
        let line = q.pop().unwrap();
        assert_eq!(line.text, "still here, chat");
        assert_eq!(line.emotion, Some(AituberTag::Relaxed));
        assert_eq!(line.priority, Priority::Low);
    }

    #[test]
    fn commentary_describes_latest_frame_on_cadence() {
        let mut mode = CommentaryMode::new(FixedVision, 2_000);
        let mut q = SpeakQueue::new(8);
        mode.on_frame(frame(1));
        mode.on_frame(frame(2));
        assert!(mode.tick(&mut q, 0).is_empty());
        let first = q.pop().unwrap();
        assert_eq!(first.text, "frame 2 on screen");
        assert_eq!(first.priority, Priority::Normal);
        // Inside the interval: nothing new.
        assert!(mode.tick(&mut q, 1_000).is_empty());
        assert!(q.is_empty());
        // On cadence again: the latest frame is re-described.
        assert!(mode.tick(&mut q, 2_000).is_empty());
        assert_eq!(q.pop().unwrap().text, "frame 2 on screen");
    }

    #[test]
    fn slide_deck_narrates_in_order_notes_preferred() {
        let deck = Deck::load(vec![
            slide("Intro", "body one", "notes one"),
            slide("Middle", "body two", ""),
            slide("End", "", "final notes"),
        ])
        .unwrap();
        let mut mode = SlideMode::new(deck);
        let mut q = SpeakQueue::new(8);
        assert!(mode.begin(&mut q).is_empty());
        assert_eq!(q.pop().unwrap().text, "notes one");
        assert!(mode.advance(&mut q).is_empty());
        let second = q.pop().unwrap();
        assert_eq!(second.text, "Middle\nbody two");
        assert_eq!(second.priority, Priority::Normal);
        assert!(mode.advance(&mut q).is_empty());
        assert_eq!(q.pop().unwrap().text, "final notes");
        let events = mode.advance(&mut q);
        assert_eq!(events, vec![ModeEvent::DeckCompleted]);
        assert!(mode.is_finished());
    }

    #[test]
    fn crosswalk_round_trips_aituber_identity_on_all_six() {
        for tag in AituberTag::ALL {
            let face = aituber_to_emotion(tag);
            let back = match face.emoji {
                None => AituberTag::Neutral,
                Some(emoji) => emotion_to_aituber(emoji).unwrap(),
            };
            assert_eq!(back, tag);
        }
        assert_eq!(
            aituber_to_emotion(AituberTag::Neutral),
            EmotionFace::NEUTRAL
        );
        assert_eq!(aituber_to_emotion(AituberTag::Relaxed).expression, "cool");
        assert_eq!(
            aituber_to_emotion(AituberTag::Relaxed).motion_group,
            "Confident"
        );
        assert_eq!(IDLE_MOTION_GROUP, "Idle");
    }

    #[test]
    fn crosswalk_round_trips_emotion_identity_on_paired_subset() {
        for emoji in ['😊', '😢', '😤', '😲', '😎'] {
            let tag = emotion_to_aituber(emoji).unwrap();
            assert_eq!(aituber_to_emotion(tag).emoji, Some(emoji));
        }
    }

    #[test]
    fn text_translation_preserves_clean_text_and_offsets() {
        let line = translate_aituber_to_emotion("[neutral]Good morning![happy]Thank you").unwrap();
        assert_eq!(line.clean, "Good morning!Thank you");
        assert_eq!(
            line.markers,
            vec![(0, EmotionFace::NEUTRAL), (13, emotion_face('😊').unwrap()),]
        );
        let back = translate_emotion_to_aituber("[EMOTION:😊]hi there[EMOTION:😢]oh no").unwrap();
        assert_eq!(back.clean, "hi thereoh no");
        assert_eq!(
            back.markers,
            vec![(0, AituberTag::Happy), (8, AituberTag::Sad)]
        );
        // Render round-trips the aituber dialect exactly.
        let parsed = parse_aituber("[happy]hello[sad]bye").unwrap();
        assert_eq!(render_aituber(&parsed), "[happy]hello[sad]bye");
        let parsed = parse_emotion("[EMOTION:😊]hello").unwrap();
        assert_eq!(render_emotion(&parsed), "[EMOTION:😊]hello");
    }

    // ---- adversarial ------------------------------------------------

    #[test]
    fn queue_overflow_drops_oldest_lowest_and_counts() {
        let mut q = SpeakQueue::new(2);
        let mk = |text: &str, priority| Utterance {
            text: text.to_string(),
            emotion: None,
            priority,
        };
        assert_eq!(q.push(mk("low-1", Priority::Low)), PushOutcome::Queued);
        assert_eq!(q.push(mk("high", Priority::High)), PushOutcome::Queued);
        assert_eq!(
            q.push(mk("normal", Priority::Normal)),
            PushOutcome::DroppedOldest
        );
        assert_eq!(q.dropped(), 1);
        assert_eq!(q.pop().unwrap().text, "high");
        assert_eq!(q.pop().unwrap().text, "normal");
    }

    #[test]
    fn queue_incoming_below_everything_is_itself_dropped() {
        let mut q = SpeakQueue::new(1);
        let mk = |priority| Utterance {
            text: "x".to_string(),
            emotion: None,
            priority,
        };
        q.push(mk(Priority::High));
        assert_eq!(q.push(mk(Priority::Low)), PushOutcome::DroppedIncoming);
        assert_eq!(q.dropped(), 1);
        assert_eq!(q.pop().unwrap().priority, Priority::High);
    }

    #[test]
    fn queue_zero_capacity_clamps_to_one() {
        let mut q = SpeakQueue::new(0);
        let mk = |priority| Utterance {
            text: "x".to_string(),
            emotion: None,
            priority,
        };
        assert_eq!(q.push(mk(Priority::Low)), PushOutcome::Queued);
        assert_eq!(q.push(mk(Priority::Low)), PushOutcome::DroppedOldest);
        assert_eq!(q.len(), 1);
    }

    #[test]
    fn empty_chat_stream_and_max_ticks_never_panic() {
        let mut mode = CommentMode::new(EchoResponder, CannedIdle(vec!["idle"]), 1_000);
        let mut q = SpeakQueue::new(4);
        // No chat ever: quiet from the start, continuation fires.
        assert!(mode.tick(&mut q, 0).is_empty());
        assert_eq!(q.pop().unwrap().priority, Priority::Low);
        // Saturating time arithmetic: no overflow, no panic.
        assert!(mode.tick(&mut q, u64::MAX).is_empty());
        assert_eq!(mode.state(), CommentState::Quiet);
    }

    #[test]
    fn vision_failure_is_counted_and_the_mode_continues() {
        let mut mode = CommentaryMode::new(FailOnFrame(7), 1_000);
        let mut q = SpeakQueue::new(8);
        mode.on_frame(frame(7));
        let events = mode.tick(&mut q, 0);
        assert_eq!(
            events,
            vec![ModeEvent::VisionFailed {
                frame_id: 7,
                failures: 1
            }]
        );
        assert!(q.is_empty());
        mode.on_frame(frame(8));
        assert!(mode.tick(&mut q, 1_000).is_empty());
        assert_eq!(q.pop().unwrap().text, "frame 8 described");
        assert_eq!(mode.failures(), 1);
    }

    #[test]
    fn frameless_commentary_ticks_do_nothing() {
        let mut mode = CommentaryMode::new(FixedVision, 100);
        let mut q = SpeakQueue::new(4);
        assert!(mode.tick(&mut q, 0).is_empty());
        assert!(mode.tick(&mut q, u64::MAX).is_empty());
        assert!(q.is_empty());
        assert_eq!(mode.failures(), 0);
    }

    #[test]
    fn malformed_decks_are_refused_by_name() {
        assert_eq!(Deck::load(vec![]).unwrap_err(), DeckError::EmptyDeck);
        let err = Deck::load(vec![slide("ok", "", ""), slide("  ", "", " ")]).unwrap_err();
        assert_eq!(err, DeckError::EmptySlide { index: 1 });
    }

    #[test]
    fn unknown_tag_reply_is_refused_never_spoken() {
        let mut mode = CommentMode::new(
            ScriptResponder(vec!["[cheerful]hello".to_string()]),
            CannedIdle(vec![]),
            1_000,
        );
        let mut q = SpeakQueue::new(4);
        let events = mode.on_chat(&mut q, &chat("rin", 0));
        assert!(matches!(
            events[1],
            ModeEvent::LineRefused {
                reason: CrosswalkError::UnknownTag(_)
            }
        ));
        assert!(q.is_empty());
    }

    #[test]
    fn unpaired_emotion_tags_refuse_no_counterpart() {
        for emoji in [
            '🤩', '😏', '💪', '😳', '🤔', '👀', '😅', '🙄', '💕', '😂', '🔥', '✨',
        ] {
            assert_eq!(
                emotion_to_aituber(emoji),
                Err(CrosswalkError::NoCounterpart),
                "emoji {emoji}"
            );
        }
        // And at text level the whole line refuses.
        assert_eq!(
            translate_emotion_to_aituber("[EMOTION:😂]lol").unwrap_err(),
            CrosswalkError::NoCounterpart
        );
    }

    #[test]
    fn unknown_tags_refuse_in_both_dialects() {
        assert!(matches!(
            parse_aituber("[cheerful]hi"),
            Err(CrosswalkError::UnknownTag(_))
        ));
        assert!(matches!(
            parse_emotion("[happy]hi"),
            Err(CrosswalkError::UnknownTag(_))
        ));
        assert!(matches!(
            parse_emotion("[EMOTION:🦄]hi"),
            Err(CrosswalkError::UnknownTag(_))
        ));
        assert_eq!(
            emotion_to_aituber('🦄'),
            Err(CrosswalkError::UnknownTag("🦄".to_string()))
        );
    }

    #[test]
    fn non_tag_brackets_and_unterminated_brackets_stay_literal() {
        // Whitespace or punctuation inside the brackets:
        // not tag-shaped, ordinary text.
        let parsed = parse_aituber("see [hello world] and [p. 3] ok").unwrap();
        assert_eq!(parsed.clean, "see [hello world] and [p. 3] ok");
        assert!(parsed.markers.is_empty());
        let parsed = parse_aituber("a [happy").unwrap();
        assert_eq!(parsed.clean, "a [happy");
        assert!(parsed.markers.is_empty());
        // But a tag-shaped single word refuses by name —
        // the documented strictness of the refusal rule.
        assert!(matches!(
            parse_aituber("see [sic] here"),
            Err(CrosswalkError::UnknownTag(_))
        ));
    }

    #[test]
    fn empty_emotion_value_is_skipped_not_recorded() {
        let parsed = parse_emotion("[EMOTION:]plain").unwrap();
        assert_eq!(parsed.clean, "plain");
        assert!(parsed.markers.is_empty());
    }

    #[test]
    fn advance_past_end_is_idempotent_completion_exactly_once() {
        let deck = Deck::load(vec![slide("only", "", "")]).unwrap();
        let mut mode = SlideMode::new(deck);
        let mut q = SpeakQueue::new(4);
        mode.begin(&mut q);
        q.pop();
        assert_eq!(mode.advance(&mut q), vec![ModeEvent::DeckCompleted]);
        assert!(mode.advance(&mut q).is_empty());
        assert!(mode.advance(&mut q).is_empty());
        assert!(mode.is_finished());
    }

    #[test]
    fn unknown_tag_slide_narration_refused_traversal_continues() {
        let deck = Deck::load(vec![
            slide("", "", "[cheerful]bad notes"),
            slide("good", "", ""),
        ])
        .unwrap();
        let mut mode = SlideMode::new(deck);
        let mut q = SpeakQueue::new(4);
        let events = mode.begin(&mut q);
        assert!(matches!(
            events[0],
            ModeEvent::LineRefused {
                reason: CrosswalkError::UnknownTag(_)
            }
        ));
        assert!(q.is_empty());
        assert!(mode.advance(&mut q).is_empty());
        assert_eq!(q.pop().unwrap().text, "good");
    }
}
