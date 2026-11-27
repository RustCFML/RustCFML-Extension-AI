//! Tools from component metadata.
//!
//! A public function carrying a `tool` annotation becomes a tool. The
//! annotation's text is the description the model reads; `tool=true` (or a
//! bare `@tool`) falls back to the function's `hint`. Arguments become a
//! JSON schema: CFML types map to JSON types, `required` to `required`, and
//! each argument's hint — or a doc-comment `@argName text` line — to its
//! description.
//!
//! ```cfml
//! /**
//!  * Current weather for a city.
//!  * @city The city name, e.g. Paris
//!  */
//! public string function weather( required string city ) tool=true { … }
//!
//! public numeric function price( required string ticker ) tool="Latest price for a ticker" { … }
//! ```

use serde_json::{json, Map, Value as Json};

use crate::types::ToolSpec;

#[derive(Clone, Debug, PartialEq)]
pub struct ComponentTool {
    pub spec: ToolSpec,
    /// The method to invoke, as the component names it.
    pub method: String,
}

fn get<'a>(o: &'a Map<String, Json>, key: &str) -> Option<&'a Json> {
    o.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

fn text(v: Option<&Json>) -> Option<String> {
    match v? {
        Json::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Json::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn is_flag(s: &str) -> bool {
    matches!(s.to_ascii_lowercase().as_str(), "true" | "yes" | "1" | "")
}

/// The JSON-schema type for a CFML argument type.
pub fn json_type(cfml: &str) -> Json {
    match cfml.trim().to_ascii_lowercase().as_str() {
        "string" | "uuid" | "guid" | "variablename" | "xml" => json!({ "type": "string" }),
        "email" => json!({ "type": "string", "format": "email" }),
        "date" | "datetime" => json!({ "type": "string", "format": "date-time" }),
        "numeric" | "number" | "float" | "double" => json!({ "type": "number" }),
        "integer" | "int" => json!({ "type": "integer" }),
        "boolean" | "bool" => json!({ "type": "boolean" }),
        "array" => json!({ "type": "array" }),
        "struct" | "object" => json!({ "type": "object" }),
        // `any`, untyped, and component types: no constraint the model
        // could satisfy better than by reading the description.
        _ => json!({}),
    }
}

/// The tools a component's metadata declares, its parents' included.
pub fn tools_from_metadata(meta: &Json) -> Result<Vec<ComponentTool>, String> {
    let mut out: Vec<ComponentTool> = Vec::new();
    let mut level = Some(meta);
    let mut depth = 0;
    while let Some(m) = level {
        let Some(o) = m.as_object() else { break };
        if let Some(Json::Array(fns)) = get(o, "functions") {
            for f in fns {
                let Some(f) = f.as_object() else { continue };
                if let Some(t) = function_tool(f)? {
                    // A child's override wins over its parent's.
                    if !out.iter().any(|x| x.method.eq_ignore_ascii_case(&t.method)) {
                        out.push(t);
                    }
                }
            }
        }
        level = get(o, "extends");
        depth += 1;
        if depth > 32 {
            break;
        }
    }
    Ok(out)
}

fn function_tool(f: &Map<String, Json>) -> Result<Option<ComponentTool>, String> {
    let Some(tool) = get(f, "tool") else {
        return Ok(None);
    };
    let tool_text = match tool {
        Json::Bool(false) => return Ok(None),
        Json::String(s) if matches!(s.to_ascii_lowercase().as_str(), "false" | "no" | "0") => {
            return Ok(None)
        }
        other => text(Some(other)).unwrap_or_default(),
    };
    let name = text(get(f, "name")).ok_or("a function in the metadata has no name")?;
    let access = text(get(f, "access"))
        .unwrap_or_else(|| "public".into())
        .to_ascii_lowercase();
    if access != "public" && access != "remote" {
        return Err(format!(
            "function [{name}] is marked as a tool but is {access}; a tool must be public"
        ));
    }
    let description = if !is_flag(&tool_text) {
        tool_text
    } else {
        text(get(f, "hint"))
            .or_else(|| text(get(f, "description")))
            .unwrap_or_else(|| name.clone())
    };
    let mut properties = Map::new();
    let mut required = Vec::new();
    if let Some(Json::Array(params)) = get(f, "parameters") {
        for p in params {
            let Some(p) = p.as_object() else { continue };
            let Some(pname) = text(get(p, "name")) else {
                continue;
            };
            let mut schema = json_type(&text(get(p, "type")).unwrap_or_default());
            let desc = text(get(p, "hint"))
                .or_else(|| text(get(p, "description")))
                // A doc-comment `@city The city name` lands on the function.
                .or_else(|| text(get(f, &pname)).filter(|d| !is_flag(d)));
            if let (Some(d), Some(obj)) = (desc, schema.as_object_mut()) {
                obj.insert("description".into(), Json::String(d));
            }
            let is_required = match get(p, "required") {
                Some(Json::Bool(b)) => *b,
                Some(Json::String(s)) => matches!(s.to_ascii_lowercase().as_str(), "true" | "yes"),
                _ => false,
            };
            if is_required {
                required.push(Json::String(pname.clone()));
            }
            properties.insert(pname, schema);
        }
    }
    Ok(Some(ComponentTool {
        spec: ToolSpec {
            name: name.clone(),
            description,
            parameters: json!({ "type": "object", "properties": properties, "required": required }),
        },
        method: name,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape RustCFML's getMetadata() returns, trimmed.
    fn meta() -> Json {
        json!({
            "name": "Tools",
            "functions": [
                { "name": "getWeather", "access": "public", "returntype": "string",
                  "parameters": [
                    { "name": "city", "type": "string", "required": true },
                    { "name": "days", "type": "numeric", "required": false, "default": 1 }
                  ],
                  "tool": "true", "city": "The city name", "hint": "Get the current weather for a city." },
                { "name": "price", "access": "public", "parameters": [
                    { "name": "ticker", "type": "string", "required": true, "hint": "Symbol" } ],
                  "tool": "Look up a stock price" },
                { "name": "notATool", "access": "public", "parameters": [] },
                { "name": "off", "access": "public", "parameters": [], "tool": "false" }
            ],
            "extends": { "name": "Base", "functions": [
                { "name": "inherited", "access": "public", "parameters": [], "tool": "From the parent" },
                { "name": "price", "access": "public", "parameters": [], "tool": "Parent's price" }
            ] }
        })
    }

    #[test]
    fn annotated_public_functions_become_tools_with_their_arguments() {
        let tools = tools_from_metadata(&meta()).unwrap();
        let names: Vec<_> = tools.iter().map(|t| t.method.as_str()).collect();
        assert_eq!(names, ["getWeather", "price", "inherited"]);
        let w = &tools[0].spec;
        assert_eq!(w.description, "Get the current weather for a city.");
        assert_eq!(w.parameters["required"], json!(["city"]));
        assert_eq!(
            w.parameters["properties"]["city"]["description"],
            "The city name"
        );
        assert_eq!(w.parameters["properties"]["days"]["type"], "number");
    }

    #[test]
    fn the_annotation_text_is_the_description_and_a_child_overrides_its_parent() {
        let tools = tools_from_metadata(&meta()).unwrap();
        assert_eq!(tools[1].spec.description, "Look up a stock price");
        assert_eq!(
            tools[1].spec.parameters["properties"]["ticker"]["description"],
            "Symbol"
        );
    }

    #[test]
    fn a_private_tool_is_an_error_not_a_silent_omission() {
        let m = json!({ "functions": [ { "name": "x", "access": "private", "tool": "true" } ] });
        assert!(tools_from_metadata(&m).unwrap_err().contains("public"));
    }
}
