//! Stacks (W8, §7) in the simulator: which stacks `up` starts and in what
//! order, the isolation of worktrees, port leases, and the commands, driven
//! through a fake driver that records what it is asked.

mod commands;
mod isolation;
mod leases;
mod selection;
mod shared;
