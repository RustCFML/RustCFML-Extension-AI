<cfscript>
/**
 * A turn budget set on the agent, so a multi-step tool chain finishes
 * without a per-prompt maxTurns. A tool that throws (division by zero)
 * reaches the model as a tool error.
 * Mirrors Rig's examples/agent_with_default_max_turns (Rig's default is one
 * model call; the extension's is ten, so this sets it explicitly).
 */
include "_provider.cfm";

xy = {
	type = "object",
	properties = { x = { type = "number" }, y = { type = "number" } },
	required = [ "x", "y" ]
};

agent = model.agent()
	.instructions( "You are an assistant that must use the available tools for arithmetic. Never compute the result yourself." )
	.maxTurns( 10 )
	.tool( "add", "Add x and y together", xy, function( x, y ) { return int( arguments.x + arguments.y ); } )
	.tool( "divide", "Compute the quotient of x and y.", xy, function( x, y ) {
		if ( arguments.y == 0 ) {
			throw( type = "math", message = "division by zero" );
		}
		return int( arguments.x / arguments.y );
	} );

say( agent.run( "Calculate (3 + 5) / 4 and describe the result." ).text );
</cfscript>
