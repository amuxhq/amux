//! Runs of each app's core a seed decides, every step checked against
//! what always holds (`app_world::seeds`). They live beside the world rather
//! than with each app because each walks thousands of seeds, a process of
//! its own apiece. A failure prints its seed; `APP_SEED=<seed>` runs it
//! again.

mod desk;
mod phone;
mod term;
