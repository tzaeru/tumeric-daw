//! Reading the notes out of an answer: JSON only, every note checked against the pattern.

use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use song::{Note, Tick};

/// The most notes an answer may hold.
pub const MAX_NOTES: usize = 1024;

/// The velocity of a note the answer gives none for, as the song format's own default.
const DEFAULT_VELOCITY: f32 = 0.8;

/// The answer's shape as a JSON Schema, for engines that can hold the model to one. The ranges
/// are checked by [`parse`]: schema validators differ in the number limits they support.
pub const SCHEMA: &str = r#"{"type":"object","properties":{"notes":{"type":"array","items":{"type":"object","properties":{"start":{"type":"integer"},"length":{"type":"integer"},"key":{"type":"integer"},"velocity":{"type":"number"}},"required":["start","length","key","velocity"],"additionalProperties":false}}},"required":["notes"],"additionalProperties":false}"#;

/// The notes in `answer` for a pattern `pattern_length` ticks long, by start and then key.
///
/// The answer is `{"notes":[{"start":0,"length":96,"key":60,"velocity":0.8}]}` (a bare list of
/// notes is taken too), alone or in one code fence. Each note must start inside the pattern,
/// last at least a tick, sit on a key 0..=127 and have a velocity 0..=1; one that does not
/// refuses the whole answer, as does an answer with no notes or more than [`MAX_NOTES`]. A
/// note running past the pattern's end is cut there, where it would stop sounding anyway.
pub fn parse(answer: &str, pattern_length: Tick) -> Result<Vec<Note>> {
    let text = without_fence(answer);
    if text.is_empty() {
        bail!("the answer is empty");
    }
    let json: Value = serde_json::from_str(text)
        .map_err(|e| anyhow!("the answer is not JSON ({e}): {}", excerpt(text)))?;
    let list = match &json {
        Value::Array(list) => list,
        Value::Object(fields) => fields
            .get("notes")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("the answer has no list of notes: {}", excerpt(text)))?,
        _ => bail!("the answer has no list of notes: {}", excerpt(text)),
    };
    if list.is_empty() {
        bail!("the answer holds no notes");
    }
    if list.len() > MAX_NOTES {
        bail!(
            "the answer holds {} notes; at most {MAX_NOTES} are taken",
            list.len()
        );
    }
    let mut notes = Vec::with_capacity(list.len());
    for (index, value) in list.iter().enumerate() {
        let note = note(value, pattern_length).map_err(|e| anyhow!("note {}: {e}", index + 1))?;
        notes.push(note);
    }
    notes.sort_by_key(|n| (n.start, n.key));
    Ok(notes)
}

fn note(value: &Value, pattern_length: Tick) -> Result<Note, String> {
    if !value.is_object() {
        return Err(format!("{value} is not a note"));
    }
    let start = whole(value, "start")?;
    let length = whole(value, "length")?;
    let key = whole(value, "key")?;
    let velocity = match value.get("velocity") {
        None | Some(Value::Null) => DEFAULT_VELOCITY as f64,
        Some(v) => v
            .as_f64()
            .ok_or_else(|| format!("velocity {v} is not a number"))?,
    };
    if start >= pattern_length {
        return Err(format!(
            "start {start} is outside the pattern's {pattern_length} ticks"
        ));
    }
    if length < 1 {
        return Err("length must be at least 1".into());
    }
    if key > 127 {
        return Err(format!("key {key} is not within 0..=127"));
    }
    if !(0.0..=1.0).contains(&velocity) {
        return Err(format!("velocity {velocity} is not within 0..=1"));
    }
    Ok(Note {
        start,
        length: length.min(pattern_length - start),
        key: key as u8,
        velocity: velocity as f32,
    })
}

/// A field holding a whole number that is not negative; `96.0` counts as one.
fn whole(note: &Value, field: &str) -> Result<u64, String> {
    let value = note.get(field).ok_or_else(|| format!("no {field}"))?;
    let from_float = || {
        let float = value.as_f64()?;
        (float >= 0.0 && float.fract() == 0.0 && float <= u64::MAX as f64).then_some(float as u64)
    };
    value
        .as_u64()
        .or_else(from_float)
        .ok_or_else(|| format!("{field} {value} is not a whole number from 0 up"))
}

/// `answer` trimmed, and without the code fence around it if it has one.
fn without_fence(answer: &str) -> &str {
    let text = answer.trim();
    let Some(fenced) = text.strip_prefix("```") else {
        return text;
    };
    // The opening fence's line may name a language.
    let body = fenced.split_once('\n').map_or(fenced, |(_, body)| body);
    body.trim_end().strip_suffix("```").unwrap_or(body).trim()
}

/// The start of `text` on one line, to show what came instead of notes.
fn excerpt(text: &str) -> String {
    const SHOWN: usize = 160;
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(SHOWN) {
        Some((cut, _)) => format!("{}...", &line[..cut]),
        None => line,
    }
}
