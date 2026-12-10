//! actlog core: CSV parsing, unit handling, rule-based detectors, verdict text, synthetic sample.
//! Pure Rust, no dependencies, host-testable.
mod detect;
mod parse;
mod sample;
mod text;
pub use detect::*;
pub use parse::*;
pub use sample::sample_csv;
pub use text::*;
#[cfg(test)]
mod tests;
