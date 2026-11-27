<cfinclude template="support/assert.cfm">
<cfscript>
writeOutput( "Anthropic format (against the fake /v1/messages)" & chr(10) );

claude = function() {
	return AI( "anthropic", { apiKey = "test-key", baseUrl = BASE, timeout = 10000 } ).model( "claude-test" );
};

check( "it really speaks the Messages API", function() {
	eq( claude().chat( "[[route]]", { maxTokens = 50 } ).text, "route: anthropic-messages", "the endpoint that answered" );
} );

check( "chat over the Messages API", function() {
	var r = claude().chat( "hi claude", { system = "be kind", maxTokens = 100 } );
	eq( r.text, "echo: hi claude | system: be kind", "text" );
	eq( r.usage.inputTokens, 10, "inputTokens" );
	eq( r.usage.outputTokens, 5, "outputTokens" );
} );

check( "a tool loop over the Messages API", function() {
	var r = claude().agent().maxTokens( 200 )
		.tool( "weather", "w", { type = "object", properties = { city = { type = "string" } } }, function( city ) { return "dry in " & arguments.city; } )
		.run( "[[call:weather:{""city"":""York""}]]" );
	eq( r.text, "Results: dry in York", "text" );
	eq( r.usage.totalTokens, 30, "usage" );
} );

check( "streaming over the Messages API", function() {
	var deltas = [];
	var r = claude().agent().maxTokens( 200 ).stream( "stream this please", function( d ) { arrayAppend( deltas, arguments.d ); } );
	eq( arrayToList( deltas, "" ), r.text, "deltas" );
	eq( r.text, "echo: stream this please", "text" );
} );

check( "documents go as document blocks and citations come back", function() {
	var r = claude().agent().maxTokens( 200 ).run( "[[cite]] what does it say?", {
		documents = [ { text = "Dock Seven is open. Dock Eight is shut.", title = "Docks", citations = true } ]
	} );
	eq( r.text, "The document says: Dock Seven is open.", "text" );
	eq( arrayLen( r.citations ), 1, "one citation" );
	eq( r.citations[1].sources[1].cited_text, "Dock Seven is open.", "cited text" );
} );

finish();
</cfscript>
