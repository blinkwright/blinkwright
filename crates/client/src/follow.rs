//! What takes long tells how far it is, and can be ended.

/// A part of creating a project with a program of ST.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// The program starts and reads the chip.
    Chip,
    Code,
    /// What Blinkwright adds to it.
    Prepare,
}

/// Who wants to know it, or to end it.
pub trait Follower {
    fn is_cancelled(&self) -> bool;

    fn begins(&self, _: Part) {}

    /// What the program writes, in whole lines.
    fn says(&self, _: &str) {}
}

/// Most only want to end it.
impl<F: Fn() -> bool> Follower for F {
    fn is_cancelled(&self) -> bool {
        self()
    }
}
