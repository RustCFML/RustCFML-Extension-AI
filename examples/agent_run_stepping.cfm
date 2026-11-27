<cfscript>
/**
 * Driving the agent loop by hand, one step at a time, with the run's state
 * stored as JSON between steps; then the same prompt run whole, with a hook
 * logging each tool call.
 * Mirrors Rig's examples/agent_run_stepping (AgentRun and a ToolLoggerHook).
 */
include "_provider.cfm";

calculator = model.agent()
	.instructions( "You are a calculator. Always use the provided tools to compute results." )
	.tool( "add", "Add x and y together",
		{ type = "object", properties = { x = { type = "number", description = "The first number to add" }, y = { type = "number", description = "The second number to add" } }, required = [ "x", "y" ] },
		function( x, y ) { return int( arguments.x + arguments.y ); } );

say( "--- Part 1: stepping by hand ---" );
s = calculator.step( "What is 2 + 5?" );
calls = 0;
usedTokens = 0;
while ( true ) {
	if ( s.step == "model" ) {
		calls++;
		usedTokens += s.usage.totalTokens;
		say( "→ model call ###calls#" );
	}
	if ( s.done ) {
		break;
	}
	if ( arrayLen( s.pending ) ) {
		// The run is plain data: store it, and step on from what was stored.
		stored = serializeJSON( s.messages );
		for ( p in s.pending ) {
			say( "→ executing #p.name#(#serializeJSON( p.args )#)" );
		}
		s = calculator.step( stored );
		continue;
	}
	if ( calls >= 2 ) {
		throw( type = "rig.maxTurns", message = "stepped past 2 model calls" );
	}
	s = calculator.step( s.messages );
}
say( "✓ " & s.text );
say( "  #calls# model call(s), #usedTokens# total tokens" );

say( chr( 10 ) & "--- Part 2: run() with a tool-logging hook ---" );
r = calculator
	.on( "toolCall", function( call ) { say( "[hook] tool call: #call.name#(#serializeJSON( call.args )#)" ); } )
	.run( "What is 2 + 5?", { maxTurns = 2 } );
say( "✓ " & r.text );
say( "  #r.turns# model call(s), #r.usage.totalTokens# total tokens" );
</cfscript>
