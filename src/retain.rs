//! CFML values the extension keeps beyond the call that handed them over:
//! the closure given to `.tool( name, desc, schema, closure )` and the
//! component instance given to `.tools( instance )`.
//!
//! The one place that decides how. Today that is the ABI's tier-2 rooting
//! (`ctx.root()` / `Rooted`, "Values that outlive a call" in the engine's
//! extensions guide): the engine keeps the value alive, and a later call
//! brings it back as a handle in its own `Ctx` and calls it on its own CFML
//! thread. The engine's planned retained-values API (`value.retain()`,
//! `retained.value(&ctx)`, `retained.call(&ctx, args)`; see
//! docs/abi-proposal.md) is the same contract under a dedicated name; when it
//! lands, this file switches to it and nothing else changes.
//!
//! What it does not do: call CFML from the service thread. A kept value is
//! only ever resolved and called on the CFML thread that is running the
//! agent, which is why tool calls cross back over a channel (see bridge.rs).

use rustcfml_module::{Ctx, Result, Rooted, Value};

/// A kept CFML value. `Send + Sync` (it is an id), released on drop.
pub struct Kept(Rooted);

impl Kept {
    pub fn keep(ctx: &Ctx, v: Value<'_>) -> Result<Kept> {
        Ok(Kept(ctx.root(v)?))
    }

    /// The value, as a handle valid for the current call on this thread.
    pub fn value<'a>(&self, ctx: &'a Ctx) -> Value<'a> {
        self.0.get(ctx)
    }
}
