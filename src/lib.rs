//! RustCFML extension: Rig for CFML.
//!
//! `AI( provider [, options] )` gives a provider; `.model( name )` a model on
//! it, with `chat()` and `embed()`; `.agent()` a builder whose `run()`,
//! `stream()` and `resume()` drive a tool-using loop. See README.md.

mod agent;
mod backend;
mod bridge;
mod convert;
mod mcp;
mod objects;
mod retain;
mod runtime;
mod schema;
mod types;

use rustcfml_module::{abi, module, Ctx, Result, Value};

/// The Rig release this build wraps. Kept in step with Cargo.toml by a test.
pub const RIG_VERSION: &str = "0.47.1";

/// `AI( providerOrRef [, options] )`
fn ai<'a>(ctx: &'a Ctx, args: &[Value<'a>]) -> Result<Value<'a>> {
    Ok(ctx.new_object(objects::CfmlAi::create(args)?))
}

/// `rigVersion()` — what this build is and can reach, for support questions.
fn rig_version<'a>(ctx: &'a Ctx, _args: &[Value<'a>]) -> Result<Value<'a>> {
    let out = ctx.strukt();
    out.put("extension", ctx.string(env!("CARGO_PKG_VERSION")))?;
    out.put("rig", ctx.string(RIG_VERSION))?;
    let formats = ctx.array();
    for f in ["openai", "anthropic", "gemini"] {
        formats.push(ctx.string(f))?;
    }
    out.put("formats", formats)?;
    let vendors = ctx.array();
    for v in backend::rig::vendors() {
        vendors.push(ctx.string(v))?;
    }
    out.put("vendors", vendors)?;
    out.put("mcp", ctx.bool(true))?;
    Ok(out)
}

/// `isAIObject( value )`
fn is_ai_object<'a>(ctx: &'a Ctx, args: &[Value<'a>]) -> Result<Value<'a>> {
    let is = args
        .first()
        .map(|v| {
            matches!(
                v.native_class_name().unwrap_or(""),
                "AI" | "AIModel" | "AIAgent"
            )
        })
        .unwrap_or(false);
    Ok(ctx.bool(is))
}

// module! takes a literal here, not env!(): keep it in step with Cargo.toml.
// `ext build` names the .rcx from this, so a stale one ships a new build under
// the old version. The test below fails if they drift.
//
// Tier 3: tools run CFML (closures, component methods), and `.tool()` keeps
// a closure beyond the call that passed it.
module! {
    name: "rig",
    version: "0.1.0",
    tier: abi::tier::EXECUTION,
    bifs: {
        "AI"          => ai,
        "rigVersion"  => rig_version,
        "isAIObject"  => is_ai_object,
    },
    classes: { objects::CfmlAi, objects::CfmlModel, objects::CfmlAgent },
}

#[cfg(test)]
mod version_tests {
    #[test]
    fn module_version_matches_cargo_toml() {
        let expected = format!("version: \"{}\",", env!("CARGO_PKG_VERSION"));
        assert!(
            include_str!("lib.rs").contains(&expected),
            "module! version in src/lib.rs does not match Cargo.toml ({})",
            env!("CARGO_PKG_VERSION")
        );
    }

    #[test]
    fn rig_version_matches_the_pinned_crate() {
        let manifest = include_str!("../Cargo.toml");
        let pin = format!("rig-core    = {{ version = \"={}\"", super::RIG_VERSION);
        assert!(
            manifest.contains(&pin),
            "RIG_VERSION does not match the rig-core pin in Cargo.toml"
        );
    }
}
