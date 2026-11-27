<cfinclude template="support/assert.cfm">
<cfscript>
writeOutput( "streaming" & chr(10) );

check( "each text delta reaches the closure, and the result matches", function() {
	var deltas = [];
	var r = fake().model( "fake-chat" ).agent().stream( "one two three four", function( d ) {
		arrayAppend( deltas, arguments.d );
	} );
	truthy( arrayLen( deltas ) >= 4, "several deltas, got #arrayLen( deltas )#" );
	eq( arrayToList( deltas, "" ), r.text, "the deltas are the text" );
	eq( r.text, "echo: one two three four", "text" );
	eq( r.usage.totalTokens, 15, "usage from the stream" );
} );

check( "a streamed run still runs tools between turns", function() {
	var deltas = [];
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", { type = "object", properties = { city = { type = "string" } } }, function( city ) { return "rain in " & arguments.city; } )
		.stream( "[[call:weather:{""city"":""Leeds""}]]", function( d ) { arrayAppend( deltas, arguments.d ); } );
	eq( r.text, "Results: rain in Leeds", "text" );
	eq( arrayToList( deltas, "" ), "Results: rain in Leeds", "only the answer streams" );
	eq( r.usage.totalTokens, 30, "usage over both turns" );
} );

check( "an onDelta that throws ends the run with its own error", function() {
	var msg = "";
	try {
		fake().model( "fake-chat" ).agent().stream( "stop me", function( d ) { throw( message = "consumer gave up", type = "consumer.stop" ); } );
	} catch ( any e ) {
		msg = e.type & ": " & e.message;
	}
	eq( msg, "consumer.stop: consumer gave up", "error" );
} );

check( "a streamed structured answer", function() {
	var r = fake().model( "fake-chat" ).agent().output( { type = "object", properties = { name = { type = "string" } }, required = [ "name" ] } )
		.stream( "[[json]]", function( d ) {} );
	eq( r.output.name, "Ada", "name" );
} );

finish();
</cfscript>
