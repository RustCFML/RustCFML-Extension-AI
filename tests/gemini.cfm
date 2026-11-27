<cfinclude template="support/assert.cfm">
<cfscript>
writeOutput( "Gemini format (against the fake generateContent)" & chr(10) );

gem = function() {
	return AI( "gemini", { apiKey = "test-key", baseUrl = BASE, timeout = 10000 } ).model( "gemini-test" );
};

check( "chat over GenerateContent", function() {
	var r = gem().chat( "hi gemini", { system = "be brief" } );
	eq( r.text, "echo: hi gemini | system: be brief", "text" );
	eq( r.usage.totalTokens, 15, "usage" );
} );

check( "a tool loop over GenerateContent", function() {
	var r = gem().agent()
		.tool( "weather", "w", { type = "object", properties = { city = { type = "string" } } }, function( city ) { return "mild in " & arguments.city; } )
		.run( "[[call:weather:{""city"":""Bath""}]]" );
	eq( r.text, "Results: mild in Bath", "text" );
	eq( r.usage.totalTokens, 30, "usage" );
} );

check( "streaming over GenerateContent", function() {
	var deltas = [];
	var r = gem().agent().stream( "stream from gemini", function( d ) { arrayAppend( deltas, arguments.d ); } );
	eq( arrayToList( deltas, "" ), r.text, "deltas" );
	eq( r.text, "echo: stream from gemini", "text" );
} );

check( "it really speaks GenerateContent, not an OpenAI fallback", function() {
	eq( AI( "gemini", { apiKey = "k", baseUrl = BASE } ).info().format, "gemini", "format" );
	eq( AI( "google", { apiKey = "k", baseUrl = BASE } ).info().format, "gemini", "the google alias" );
	eq( gem().chat( "[[route]]" ).text, "route: gemini-generate-content", "the endpoint that answered" );
} );

check( "embeddings over batchEmbedContents, with dimensions", function() {
	var vs = gem().embed( [ "a", "b" ], { dimensions = 12 } );
	eq( arrayLen( vs ), 2, "count" );
	eq( arrayLen( vs[1] ), 12, "dimensions" );
	truthy( vs[1][2] < 0, "the Gemini fake's vectors, not the OpenAI fake's" );
} );

finish();
</cfscript>
