<cfinclude template="support/assert.cfm">
<cfscript>
// Optional checks against real providers. Each block runs only when its
// variables are set, and is skipped with a note otherwise. Keys are read by
// the extension from the environment and never printed here.
//
//   OPENAI_API_KEY      [OPENAI_MODEL=gpt-5.2] [OPENAI_EMBED_MODEL=text-embedding-3-small]
//   ANTHROPIC_API_KEY   [ANTHROPIC_MODEL=claude-opus-5-5]
//   OLLAMA_BASE_URL     e.g. http://localhost:11434/v1  [OLLAMA_MODEL=qwen3:4b] [OLLAMA_EMBED_MODEL=nomic-embed-text]
writeOutput( "live providers (optional)" & chr(10) );

env = server.system.environment;
function envOr( required string name, required string fallback ) {
	return structKeyExists( env, arguments.name ) && len( env[ arguments.name ] ) ? env[ arguments.name ] : arguments.fallback;
}
function skip( required string what, required string vars ) {
	writeOutput( "  skip  #arguments.what# (set #arguments.vars# to run)" & chr(10) );
}

weatherSchema = { type = "object", properties = { city = { type = "string" } }, required = [ "city" ] };
answerSchema = { type = "object", properties = { capital = { type = "string" } }, required = [ "capital" ] };

liveSuite = function( required string label, required any ai, required string chatModel, string embedModel = "" ) {
	var m = ai.model( chatModel );
	check( "#label#: chat", function() {
		var r = m.chat( "Reply with the single word: pong", { maxTokens = 50 } );
		truthy( findNoCase( "pong", r.text ), r.text );
		truthy( r.usage.totalTokens > 0, "usage reported" );
	} );
	check( "#label#: a tool loop", function() {
		var r = m.agent().maxTokens( 400 )
			.instructions( "Use the weather tool to answer." )
			.tool( "weather", "Current weather for a city", weatherSchema, function( city ) { return "It is 21C and sunny in " & arguments.city; } )
			.run( "What is the weather in Paris?" );
		truthy( arrayLen( r.toolCalls ) >= 1, "the tool was called" );
		truthy( findNoCase( "21", r.text ) || findNoCase( "sunny", r.text ), r.text );
	} );
	check( "#label#: structured output", function() {
		var r = m.agent().maxTokens( 400 ).output( answerSchema ).run( "What is the capital of France?" );
		truthy( findNoCase( "Paris", r.output.capital ), serializeJSON( r.output ) );
	} );
	check( "#label#: streaming", function() {
		var deltas = [];
		var r = m.agent().maxTokens( 100 ).stream( "Count from 1 to 5.", function( d ) { arrayAppend( deltas, d ); } );
		eq( arrayToList( deltas, "" ), r.text, "deltas" );
	} );
	if ( len( embedModel ) ) {
		check( "#label#: embeddings", function() {
			var v = ai.model( embedModel ).embed( [ "hello", "world" ] );
			truthy( arrayLen( v ) == 2 && arrayLen( v[1] ) > 0, "two vectors" );
		} );
	}
};

if ( len( envOr( "OPENAI_API_KEY", "" ) ) ) {
	liveSuite( "openai", AI( "openai" ), envOr( "OPENAI_MODEL", "gpt-5.2" ), envOr( "OPENAI_EMBED_MODEL", "text-embedding-3-small" ) );
} else {
	skip( "OpenAI", "OPENAI_API_KEY" );
}

if ( len( envOr( "ANTHROPIC_API_KEY", "" ) ) ) {
	liveSuite( "anthropic", AI( "anthropic" ), envOr( "ANTHROPIC_MODEL", "claude-opus-5-5" ) );
} else {
	skip( "Anthropic", "ANTHROPIC_API_KEY" );
}

if ( len( envOr( "OLLAMA_BASE_URL", "" ) ) ) {
	liveSuite( "ollama", AI( "openai-compatible", { baseUrl = env.OLLAMA_BASE_URL } ), envOr( "OLLAMA_MODEL", "qwen3:4b" ), envOr( "OLLAMA_EMBED_MODEL", "nomic-embed-text" ) );
} else {
	skip( "Ollama", "OLLAMA_BASE_URL" );
}

finish();
</cfscript>
