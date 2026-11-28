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

use rustcfml_module::{abi, module, Ctx, Error, Result, Value};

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
    let hooks = ctx.array();
    for h in objects::HOOK_EVENTS {
        hooks.push(ctx.string(h))?;
    }
    out.put("hooks", hooks)?;
    Ok(out)
}

/// `rigLoad( pathOrGlob [, { ignoreErrors } ] )` — files for a model's
/// context, through Rig's loaders: `[ { path, name, text, pages } ]`, with a
/// PDF's text extracted page by page (the engine's `pdfRead()` renders pages
/// but has no text). Relative paths resolve against the process's working
/// directory, so pass `expandPath()` from a web request.
fn rig_load<'a>(ctx: &'a Ctx, args: &[Value<'a>]) -> Result<Value<'a>> {
    let pattern = convert::arg(args, 0)
        .map(|v| v.to_string())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            Error::expression("rigLoad() needs a path or a glob, e.g. expandPath( \"docs/*.pdf\" )")
        })?;
    let opts = convert::arg(args, 1).filter(|v| convert::is_struct(*v));
    let ignore = convert::opt_bool(opts, "ignoreErrors").unwrap_or(false);
    let files = backend::load_files(&pattern, ignore).map_err(|e| e.to_cfml())?;
    let out = ctx.array_with_capacity(files.len());
    for f in files {
        let s = ctx.strukt();
        let name = std::path::Path::new(&f.path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        s.put("path", ctx.string(&f.path))?;
        s.put("name", ctx.string(name))?;
        s.put("text", ctx.string(&f.text))?;
        let pages = ctx.array_with_capacity(f.pages.len());
        for p in &f.pages {
            pages.push(ctx.string(p))?;
        }
        s.put("pages", pages)?;
        out.push(s)?;
    }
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
// Tier 4 (RustCFML v0.753.0+): tools run CFML (closures, component methods)
// with the model's arguments by name, and a tool that throws is caught as data
// so the run goes on. Tier 3 gave the calls, and `.tool()` keeping a closure
// beyond the call that passed it. An older engine refuses to load this.
module! {
    name: "rig",
    version: "0.1.0",
    tier: abi::tier::EXCEPTIONS,
    bifs: {
        "AI"          => ai,
        "rigVersion"  => rig_version,
        "isAIObject"  => is_ai_object,
        "rigLoad"     => rig_load,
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
