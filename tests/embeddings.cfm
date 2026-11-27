<cfinclude template="support/assert.cfm">
<cfscript>
writeOutput( "embeddings" & chr(10) );

check( "a single string gives one vector", function() {
	var v = fake().model( "fake-embed" ).embed( "hello world" );
	truthy( isArray( v ) && arrayLen( v ) == 8, "8 floats, got #arrayLen( v )#" );
	truthy( isNumeric( v[1] ) && !isArray( v[1] ), "a flat array of numbers" );
} );

check( "an array gives one vector per input, in order", function() {
	var m = fake().model( "fake-embed" );
	var vs = m.embed( [ "alpha", "beta", "gamma" ] );
	eq( arrayLen( vs ), 3, "count" );
	eq( serializeJSON( vs[2] ), serializeJSON( m.embed( "beta" ) ), "the second is beta's" );
} );

check( "dimensions are chosen at run time", function() {
	var m = fake().model( "fake-embed" );
	eq( arrayLen( m.embed( "x", { dimensions = 32 } ) ), 32, "per call" );
	eq( arrayLen( fake().model( "fake-embed", { dimensions = 4 } ).embed( "x" ) ), 4, "per model" );
} );

check( "detail gives dimensions, count and usage", function() {
	var d = fake().model( "fake-embed" ).embed( [ "one two", "three" ], { detail = true, dimensions = 16 } );
	eq( d.dimensions, 16, "dimensions" );
	eq( d.count, 2, "count" );
	eq( d.usage.inputTokens, 3, "usage.inputTokens" );
	eq( arrayLen( d.vectors ), 2, "vectors" );
	var one = fake().model( "fake-embed" ).embed( "solo", { detail = true } );
	eq( arrayLen( one.vector ), 8, "a single input reports .vector" );
} );

check( "one OpenAI-compatible base URL serves chat and embeddings", function() {
	var ai = AI( "openai-compatible", { baseUrl = BASE & "/v1" } );
	eq( ai.model( "fake-chat" ).chat( "both" ).text, "echo: both", "chat" );
	eq( arrayLen( ai.model( "fake-embed" ).embed( "both" ) ), 8, "embed" );
} );

check( "a server that ignores the requested width is caught, not stored", function() {
	var msg = raises( "rig.provider", function() {
		fake().model( "fake-embed" ).embed( "[[ignore-dims]] x", { dimensions = 16 } );
	} );
	truthy( findNoCase( "16", msg ), msg );
} );

check( "an empty batch is refused before any request", function() {
	raises( "Expression", function() { fake().model( "fake-embed" ).embed( [] ); } );
} );

check( "Anthropic has no embeddings endpoint and says so", function() {
	var msg = raises( "rig.request", function() {
		AI( "anthropic", { apiKey = "k", baseUrl = BASE } ).model( "x" ).embed( "hi" );
	} );
	truthy( findNoCase( "embeddings", msg ), msg );
} );

finish();
</cfscript>
