<cfinclude template="support/assert.cfm">
<cfscript>
writeOutput( "tools and the agent loop" & chr(10) );

cityTool = { type = "object", properties = { city = { type = "string" } }, required = [ "city" ] };

check( "a closure given at run() is called with named arguments", function() {
	var seen = [];
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "Current weather", cityTool )
		.run( "[[call:weather:{""city"":""Paris""}]]", { tools = {
			weather = function( city ) { arrayAppend( seen, arguments.city ); return "sunny in " & arguments.city; }
		} } );
	eq( r.text, "Results: sunny in Paris", "text" );
	eq( arrayToList( seen ), "Paris", "the closure saw the argument" );
	eq( r.turns, 2, "turns" );
	eq( r.toolCalls[1].name, "weather", "toolCalls.name" );
	eq( r.toolCalls[1].args.city, "Paris", "toolCalls.args" );
	eq( r.toolCalls[1].result, "sunny in Paris", "toolCalls.result" );
	truthy( isNumeric( r.toolCalls[1].ms ), "toolCalls.ms" );
	eq( r.stopReason, "complete", "stopReason" );
} );

check( "usage is summed over every turn", function() {
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "Current weather", cityTool, function( city ) { return "ok"; } )
		.run( "[[call:weather:{""city"":""Oslo""}]]" );
	eq( r.turns, 2, "turns" );
	eq( r.usage.inputTokens, 20, "inputTokens" );
	eq( r.usage.outputTokens, 10, "outputTokens" );
	eq( r.usage.totalTokens, 30, "totalTokens" );
} );

check( "a closure kept by tool() runs later in the request, with its captured scope", function() {
	var prefix = "kept:";
	var agent = fake().model( "fake-chat" ).agent()
		.tool( "weather", "Current weather", cityTool, function( city ) { return prefix & arguments.city; } );
	var r = agent.run( "[[call:weather:{""city"":""Rome""}]]" );
	eq( r.text, "Results: kept:Rome", "text" );
	eq( agent.run( "[[call:weather:{""city"":""Bern""}]]" ).text, "Results: kept:Bern", "and again" );
} );

check( "a run() closure overrides a kept one", function() {
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, function( city ) { return "kept"; } )
		.run( "[[call:weather:{""city"":""X""}]]", { tools = { weather = function( city ) { return "given"; } } } );
	eq( r.text, "Results: given", "text" );
} );

check( "parallel calls in one turn all run, in order", function() {
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, function( city ) { return "w:" & arguments.city; } )
		.run( "[[call:weather:{""city"":""A""}]] [[call:weather:{""city"":""B""}]]" );
	eq( r.text, "Results: w:A | w:B", "text" );
	eq( arrayLen( r.toolCalls ), 2, "two calls" );
} );

check( "a component instance's tool methods become tools", function() {
	var tools = new support.WeatherTools();
	var agent = fake().model( "fake-chat" ).agent().tools( tools );
	var d = agent.describe();
	eq( arrayLen( d.tools ), 3, "weather, add and broken" );
	eq( d.tools[1].parameters.properties.city.description, "The city name", "doc-comment @param" );
	eq( d.tools[2].description, "Add two numbers", "annotation text" );
	var r = agent.run( "[[call:add:{""a"":2,""b"":40}]]" );
	eq( r.text, "Results: 42", "text" );
	eq( tools.callCount(), 1, "the same instance ran it" );
} );

check( "a component path is instantiated for the run", function() {
	var r = fake().model( "fake-chat" ).agent().tools( "support.WeatherTools" )
		.run( "[[call:weather:{""city"":""Lima""}]]" );
	eq( r.text, "Results: sunny in Lima", "text" );
} );

check( "a tool that throws becomes a tool error the model sees, and the run goes on", function() {
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, function( city ) { throw( message = "no data for " & arguments.city, type = "weather.missing" ); } )
		.run( "[[call:weather:{""city"":""Atlantis""}]]" );
	eq( r.stopReason, "complete", "stopReason" );
	truthy( r.toolCalls[1].isError, "isError" );
	truthy( findNoCase( "no data for Atlantis", r.text ), r.text );
	truthy( findNoCase( "weather.missing", r.text ), "the error type reaches the model: " & r.text );
} );

check( "a component tool that throws is a tool error too", function() {
	var r = fake().model( "fake-chat" ).agent().tools( new support.WeatherTools() ).run( "[[call:broken:{}]]" );
	truthy( r.toolCalls[1].isError, "isError" );
	truthy( findNoCase( "the component tool broke", r.text ), r.text );
} );

check( "arguments bind by name, in any order, and an optional one can be left out", function() {
	var tripTool = { type = "object", properties = { city = { type = "string" }, days = { type = "integer" } }, required = [ "city" ] };
	var agent = fake().model( "fake-chat" ).agent()
		.tool( "trip", "Plan a trip", tripTool, function( required string city, numeric days = 3 ) {
			return arguments.city & " for " & arguments.days;
		} );
	eq( agent.run( "[[call:trip:{""city"":""Oslo""}]]" ).text, "Results: Oslo for 3", "the default fills a missing argument" );
	eq( agent.run( "[[call:trip:{""days"":5,""city"":""Rome""}]]" ).text, "Results: Rome for 5", "keys in another order" );
} );

check( "a component tool's arguments bind by name too", function() {
	var r = fake().model( "fake-chat" ).agent().tools( new support.WeatherTools() )
		.run( "[[call:add:{""b"":40,""a"":2}]]" );
	eq( r.text, "Results: 42", "text" );
} );

check( "a call to an undeclared tool is answered with an error, not a crash", function() {
	var r = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, function( city ) { return "x"; } )
		.run( "[[call:nonesuch:{}]]" );
	truthy( r.toolCalls[1].isError, "isError" );
	truthy( findNoCase( "no tool named [nonesuch]", r.text ), r.text );
} );

check( "a declared tool with no implementation is refused before the run", function() {
	var msg = raises( "Expression", function() {
		fake().model( "fake-chat" ).agent().tool( "weather", "w", cityTool ).run( "hi" );
	} );
	truthy( findNoCase( "no implementation", msg ), msg );
} );

check( "the turn cap stops a model that never answers", function() {
	var calls = 0;
	var agent = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", cityTool, function( city ) { calls++; return "again"; } )
		.maxTurns( 3 );
	var msg = raises( "rig.maxTurns", function() { agent.run( "[[loop]]" ); } );
	truthy( findNoCase( "3 turn", msg ), msg );
	eq( calls, 3, "tools ran once per turn" );
	var r = agent.run( "[[loop]]", { onMaxTurns = "return" } );
	eq( r.stopReason, "maxTurns", "stopReason" );
	eq( r.turns, 3, "turns" );
	truthy( arrayLen( r.messages ) >= 7, "the conversation so far comes back" );
} );

check( "instructions, temperature and options reach the request", function() {
	var r = fake().model( "fake-chat" ).agent()
		.instructions( "You are terse." )
		.temperature( 0.2 )
		.option( "top_k", 7 )
		.run( "plain" );
	eq( r.text, "echo: plain | system: You are terse.", "text" );
	var p = fake().model( "fake-chat" ).agent().option( "top_k", 7 ).option( "custom", { x = 1 } ).run( "[[params]]" );
	var body = deserializeJSON( p.text );
	eq( body.top_k, 7, "top_k" );
	eq( body.custom.x, 1, "custom" );
} );

check( "describe() shows the builder's configuration", function() {
	var d = fake().model( "fake-chat" ).agent().instructions( "i" ).maxTurns( 4 )
		.tool( "weather", "w", cityTool, { handler = function( city ) { return 1; }, needsApproval = true } ).describe();
	eq( d.maxTurns, 4, "maxTurns" );
	eq( d.tools[1].implementation, "closure", "implementation" );
	truthy( d.tools[1].needsApproval, "needsApproval" );
} );

finish();
</cfscript>
