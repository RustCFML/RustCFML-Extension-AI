<cfinclude template="support/assert.cfm">
<cfscript>
writeOutput( "structured output" & chr(10) );

person = {
	type = "object",
	properties = { name = { type = "string" }, age = { type = "integer" } },
	required = [ "name", "age" ]
};

check( "native schema: output is a CFML struct", function() {
	var r = fake().model( "fake-chat" ).agent().output( person ).run( "[[json]]" );
	eq( r.output.name, "Ada", "name" );
	eq( r.output.age, 36, "age" );
	eq( r.outputMode, "native", "outputMode" );
	eq( r.turns, 1, "turns" );
} );

check( "invalid JSON is retried once, then accepted", function() {
	var r = fake().model( "fake-chat" ).agent().output( person, "native" ).run( "[[badjson]]" );
	eq( r.output.name, "Ada", "name" );
	eq( r.turns, 2, "turns" );
	eq( r.usage.totalTokens, 30, "both turns counted" );
} );

check( "still invalid after the retry is a rig.output error", function() {
	var msg = raises( "rig.output", function() {
		fake().model( "fake-chat" ).agent().output( person ).run( "[[alwaysbad]]" );
	} );
	truthy( findNoCase( "this is not json", msg ), msg );
} );

check( "tool mode: the answer arrives as the output tool's arguments", function() {
	var r = fake().model( "fake-chat" ).agent().output( person, "tool" ).run( "[[json]]" );
	eq( r.output.name, "Ada", "name" );
	eq( r.outputMode, "tool", "outputMode" );
} );

check( "tool mode retries arguments that do not fit the schema", function() {
	var r = fake().model( "fake-chat" ).agent().output( person, "tool" ).run( "[[badjson]]" );
	eq( r.output.age, 36, "age" );
	eq( r.turns, 2, "turns" );
} );

check( "json mode: prompted schema plus response_format json_object", function() {
	var r = fake().model( "fake-chat" ).agent().output( person, "json" ).run( "[[json]]" );
	eq( r.output.name, "Ada", "name" );
	eq( r.outputMode, "json", "outputMode" );
} );

check( "auto mode falls back to a forced tool call when the server rejects a schema", function() {
	var r = fake().model( "fake-chat" ).agent().output( person ).run( "[[reject-schema]]" );
	eq( r.output.name, "Ada", "name" );
	eq( r.outputMode, "tool", "outputMode" );
} );

check( "structured output works alongside ordinary tools", function() {
	var r = fake().model( "fake-chat" ).agent().output( person, "tool" )
		.tool( "weather", "w", { type = "object", properties = {} }, function() { return "x"; } )
		.run( "[[json]]" );
	eq( r.output.name, "Ada", "name" );
} );

check( "chat() takes a schema for a one-shot structured answer", function() {
	var r = fake().model( "fake-chat" ).chat( "[[json]]", { output = person } );
	eq( r.output.age, 36, "age" );
} );

finish();
</cfscript>
