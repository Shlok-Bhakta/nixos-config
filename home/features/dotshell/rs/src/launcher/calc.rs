// The calculator: fend, in-process, in place of qalc. Units, bases, dates
// and sums; currencies need rates from the network and are left out.
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub text: String,
    pub approx: bool,
}

/// A sum worked out and copied, newest first in the list.
#[derive(Clone, Debug)]
pub struct Sum {
    pub ask: String,
    pub got: String,
    pub approx: bool,
}

// Typing must never hang on a runaway sum ("1000000!"): give up after a while.
struct Deadline(Instant);
impl fend_core::Interrupt for Deadline {
    fn should_interrupt(&self) -> bool {
        Instant::now() > self.0
    }
}

/// The answer to `text`, or None when fend cannot make sense of it.
pub fn eval(text: &str) -> Option<Answer> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut ctx = fend_core::Context::new();
    let r = fend_core::evaluate_with_interrupt(text, &mut ctx, &Deadline(Instant::now() + Duration::from_millis(400))).ok()?;
    if r.output_is_empty() {
        return None;
    }
    let out = r.get_main_result().trim();
    if out.is_empty() {
        return None;
    }
    let (approx, out) = match out.strip_prefix("approx. ") {
        Some(rest) => (true, rest),
        None => (false, out),
    };
    Some(Answer { text: out.replace('−', "-"), approx })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn answers() {
        assert_eq!(eval("1+1"), Some(Answer { text: "2".into(), approx: false }));
        assert!(eval("pi").unwrap().approx);
        assert_eq!(eval("hello"), None);
        assert_eq!(eval("  "), None);
        assert!(eval("5 km to miles").is_some());
    }
}
