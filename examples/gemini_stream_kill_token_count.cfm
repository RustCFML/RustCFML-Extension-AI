<cfscript>
/**
 * Estimating token usage when a stream is cut off before its final usage
 * chunk: ask Gemini's countTokens for the prompt and the partial output.
 * Mirrors Rig's examples/gemini_stream_kill_token_count. Its scenarios are a
 * clean baseline, a manual kill, an injected transport error and a stall
 * caught by an 8-second per-read timeout. Here: the clean run; the kill,
 * with onDelta returning false; and a stall, as the run's own deadline
 * (RIG_STALL_MS). There is no way to inject a transport error, and no
 * per-read timeout. countTokens is not a chat endpoint, so it is called
 * with cfhttp. Needs GEMINI_API_KEY; RIG_GEMINI_MODEL overrides
 * gemini-2.5-flash, RIG_CUT_AT the 150 characters the kill waits for.
 */
include "_provider.cfm";

g = gemini();
if ( isNull( g ) ) {
	skip( "set GEMINI_API_KEY" );
}
modelName = envOr( "RIG_GEMINI_MODEL", "gemini-2.5-flash" );
writer = g.model( modelName ).agent()
	.temperature( 0.7 )
	.maxTokens( 2000 )
	.option( "generationConfig", { thinkingConfig = { thinkingBudget = 0, includeThoughts = false } } );

countTokens = function( required string text ) {
	if ( !len( arguments.text ) ) return 0;
	var base = envOr( "GEMINI_BASE_URL", "https://generativelanguage.googleapis.com" );
	cfhttp( url = base & "/v1beta/models/#modelName#:countTokens", method = "POST", result = "local.res", timeout = 30 ) {
		cfhttpparam( type = "header", name = "x-goog-api-key", value = envOr( "GEMINI_API_KEY" ) );
		cfhttpparam( type = "header", name = "Content-Type", value = "application/json" );
		cfhttpparam( type = "body", value = serializeJSON( { contents = [ { parts = [ { text = arguments.text } ] } ] } ) );
	}
	return deserializeJSON( local.res.fileContent ).totalTokens ?: 0;
};

scenario = function( required string label, required string prompt, numeric cutAt = 0, numeric deadline = 0 ) {
	say( "=== #arguments.label# ===" );
	var partial = "";
	var cut = "";
	var r = javaCast( "null", "" );
	var limit = arguments.cutAt;
	var options = arguments.deadline ? { timeout = arguments.deadline } : {};
	try {
		r = writer.stream( arguments.prompt, function( fragment ) {
			partial &= fragment;
			if ( limit && len( partial ) >= limit ) return false;
		}, options );
		if ( r.stopReason == "stopped" ) cut = "stopped by the consumer after #len( partial )# chars";
	} catch ( "rig.timeout" e ) {
		cut = e.message;
	}
	say( "partial output: #len( partial )# chars" );
	if ( !len( cut ) && !isNull( r ) && r.usage.totalTokens ) {
		var u = r.usage;
		say( "result: CLEAN — authoritative usage from final chunk" );
		say( "input=#u.inputTokens# output=#u.outputTokens# reasoning=#u.reasoningTokens# total=#u.totalTokens#" );
	} else {
		var i = countTokens( arguments.prompt );
		var o = countTokens( partial );
		say( "result: ESTIMATED via countTokens (cut: #cut#)" );
		say( "input=#i# output=#o# total=#i + o# (output is a lower bound; hidden thoughts uncounted)" );
	}
	say();
};

say( "Streams that are cut off report no final usage; countTokens estimates it." & chr( 10 ) );
essay = "Write a detailed, multi-paragraph essay (about 600 words) on the history and design philosophy of the Rust programming language.";
scenario( "clean baseline", "Reply with a single short sentence greeting." );
cutAt = val( envOr( "RIG_CUT_AT", 150 ) );
scenario( "manual kill after ~#cutAt# visible characters", essay, cutAt );
scenario( "stall, caught by the run's deadline", essay, 0, val( envOr( "RIG_STALL_MS", 8000 ) ) );
say( "Done." );
</cfscript>
