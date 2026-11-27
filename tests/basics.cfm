<cfinclude template="support/assert.cfm">
<cfscript>
writeOutput( "basics: entry points, chat, errors" & chr(10) );

check( "rigVersion() reports the extension and Rig", function() {
	var v = rigVersion();
	eq( v.extension, "0.1.0", "extension" );
	eq( v.rig, "0.47.1", "rig" );
	truthy( arrayFind( v.formats, "anthropic" ), "formats lists anthropic" );
	truthy( arrayLen( v.vendors ) > 10, "vendors lists Rig's providers" );
} );

check( "isAIObject() recognises all three classes and nothing else", function() {
	var ai = fake();
	var m = ai.model( "fake-chat" );
	truthy( isAIObject( ai ) && isAIObject( m ) && isAIObject( m.agent() ), "AI objects" );
	truthy( !isAIObject( {} ) && !isAIObject( "x" ), "not AI objects" );
} );

check( "info() describes the provider without the key", function() {
	var i = fake( { apiKey = "sk-secret" } ).info();
	eq( i.vendor, "openai-compatible", "vendor" );
	eq( i.format, "openai", "format" );
	eq( i.api, "chat", "api" );
	eq( i.keySource, "options", "keySource" );
	truthy( !findNoCase( "sk-secret", serializeJSON( i ) ), "the key never appears" );
} );

check( "models() lists the server's models", function() {
	var ids = fake().models();
	truthy( arrayFind( ids, "fake-chat" ) && arrayFind( ids, "fake-embed" ), serializeJSON( ids ) );
} );

check( "chat() with a string prompt", function() {
	var r = fake().model( "fake-chat" ).chat( "hello there" );
	eq( r.text, "echo: hello there", "text" );
	eq( r.finishReason, "stop", "finishReason" );
	eq( r.usage.inputTokens, 10, "inputTokens" );
	eq( r.usage.outputTokens, 5, "outputTokens" );
	eq( r.usage.totalTokens, 15, "totalTokens" );
	eq( r.message.role, "assistant", "message.role" );
} );

check( "chat() sends a system prompt and accepts a messages array", function() {
	var r = fake().model( "fake-chat" ).chat( [
		{ role = "system", content = "be brief" },
		{ role = "user", content = "first" },
		{ role = "assistant", content = "ok" },
		{ role = "user", content = "second" }
	] );
	eq( r.text, "echo: second | system: be brief", "text" );
	var r2 = fake().model( "fake-chat", { system = "from the model" } ).chat( "x" );
	eq( r2.text, "echo: x | system: from the model", "model default system" );
} );

check( "AI() shortcuts use the default model", function() {
	var ai = AI( BASE & "/v1", { model = "fake-chat", timeout = 10000 } );
	eq( ai.chat( "via url" ).text, "echo: via url", "text" );
	eq( ai.info().defaultModel, "fake-chat", "defaultModel" );
} );

check( "chat() can return the raw provider reply", function() {
	var r = fake().model( "fake-chat" ).chat( "raw please", { raw = true } );
	eq( r.raw.id, "chatcmpl-fake", "raw.id" );
} );

check( "params pass through to the request body untouched", function() {
	var r = fake().model( "fake-chat" ).chat( "[[params]]", { params = { top_k = 40, custom = { a = 1 } } } );
	var body = deserializeJSON( r.text );
	eq( body.top_k, 40, "top_k" );
	eq( body.custom.a, 1, "custom.a" );
} );

check( "headers reach every request", function() {
	var r = fake( { headers = { "X-Test" = "from-cfml" } } ).model( "fake-chat" ).chat( "[[headers]]" );
	eq( r.text, "x-test: from-cfml", "text" );
} );

check( "chat() with declared tools returns the calls without running them", function() {
	var r = fake().model( "fake-chat" ).chat( "[[call:lookup:{""q"":""rig""}]]", {
		tools = [ { name = "lookup", description = "Look something up", parameters = { type = "object", properties = { q = { type = "string" } } } } ]
	} );
	eq( r.finishReason, "tool_calls", "finishReason" );
	eq( r.toolCalls[1].name, "lookup", "name" );
	eq( r.toolCalls[1].args.q, "rig", "args" );
} );

check( "a 401 is a rig.auth error", function() {
	raises( "rig.auth", function() { fake().model( "fake-chat" ).chat( "[[auth]]" ); } );
} );

check( "a timeout is a catchable rig.timeout error, not a hang", function() {
	var started = getTickCount();
	var msg = raises( "rig.timeout", function() {
		fake().model( "fake-chat" ).chat( "[[slow]]", { timeout = 500 } );
	} );
	truthy( getTickCount() - started < 2500, "returned promptly (#getTickCount() - started#ms)" );
	truthy( findNoCase( "500ms", msg ), msg );
} );

check( "a wrong base URL is a clear rig.connection error naming it", function() {
	var msg = raises( "rig.connection", function() {
		AI( "openai-compatible", { baseUrl = "http://127.0.0.1:1/v1", timeout = 5000 } ).model( "m" ).chat( "hi" );
	} );
	truthy( findNoCase( "127.0.0.1:1", msg ), msg );
} );

check( "an unknown vendor with a base URL is still an error, not a silent gateway", function() {
	raises( "rig.config", function() { AI( "geminy", { baseUrl = BASE } ); } );
	eq( AI( BASE & "/v1", { provider = "litellm" } ).info().format, "openai", "a URL with a label is a gateway" );
	eq( fake().model( "fake-chat" ).chat( "[[route]]" ).text, "route: openai-chat", "the generic gateway's endpoint" );
} );

check( "an unknown vendor lists the ones Rig knows", function() {
	var msg = raises( "rig.config", function() { AI( "no-such-vendor" ); } );
	truthy( findNoCase( "anthropic", msg ) && findNoCase( "openai-compatible", msg ), msg );
} );

check( "a generic gateway without a base URL says what it needs", function() {
	var msg = raises( "rig.config", function() { AI( "openai-compatible" ); } );
	truthy( findNoCase( "baseUrl", msg ), msg );
} );

check( "a vendor that needs a key and has none says which variables it read", function() {
	if ( structKeyExists( server.system.environment, "MISTRAL_API_KEY" ) ) return;
	var msg = raises( "rig.auth", function() { AI( "mistral" ); } );
	truthy( findNoCase( "MISTRAL_API_KEY", msg ), msg );
} );

check( "vendor references and explicit formats are accepted", function() {
	var a = AI( "anthropic/claude-opus-5-5", { apiKey = "k" } );
	eq( a.info().format, "anthropic", "format" );
	eq( a.info().defaultModel, "claude-opus-5-5", "defaultModel" );
	var o = AI( "ollama/qwen3:4b" );
	eq( o.info().vendor, "ollama", "vendor" );
	eq( o.info().defaultModel, "qwen3:4b", "defaultModel" );
	eq( AI( "deepseek/chat", { apiKey = "k" } ).info().defaultModel, "chat", "a model id that looks like an alias" );
	eq( AI( "zai/anthropic", { apiKey = "k" } ).info().format, "anthropic", "vendor/format" );
	var g = AI( "my-gateway", { format = "anthropic", baseUrl = BASE, apiKey = "k" } );
	eq( g.info().format, "anthropic", "custom gateway format" );
} );

finish();
</cfscript>
