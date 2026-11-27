<cfscript>
/**
 * Forcing a tool call on the first turn only, and why forcing it on every
 * turn loops until the turn cap.
 * Mirrors Rig's examples/force_tool_first_turn: a request hook returns a
 * per-call patch, and gates it on the turn number.
 */
include "_provider.cfm";

calculator = function() {
	return model.agent()
		.instructions( "You are a calculator assistant. Use the add tool for arithmetic, then report the result." )
		.tool( "add", "Add x and y together",
			{ type = "object", properties = { x = { type = "number", description = "The first addend" }, y = { type = "number", description = "The second addend" } }, required = [ "x", "y" ] },
			function( x, y ) { return arguments.x + arguments.y; } )
		.maxTurns( 4 );
};
prompt = "What is 21 + 21? Use the add tool, then tell me the answer.";

say( "Run 1: toolChoice = required on every call" );
try {
	calculator()
		.on( "request", function( e ) { return { toolChoice = "required" }; } )
		.run( prompt );
	say( "  unexpectedly finished" );
} catch ( "rig.maxTurns" e ) {
	say( "  hit the max-turns limit after 4 model calls: the model can never answer in text while a tool is required" );
}

say( "Run 2: required on the first call only" );
r = calculator()
	.on( "request", function( e ) { if ( e.turn == 1 ) return { toolChoice = "required" }; } )
	.run( prompt );
say( "  final answer: " & r.text );
</cfscript>
