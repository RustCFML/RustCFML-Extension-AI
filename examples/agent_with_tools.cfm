<cfscript>
/**
 * Tools defined at run time: a name, a description, a JSON schema and a closure.
 * Mirrors Rig's examples/agent_with_tools (DynamicTool).
 */
include "_provider.cfm";

xy = {
	type = "object",
	properties = { x = { type = "integer" }, y = { type = "integer" } },
	required = [ "x", "y" ]
};

calculator = model.agent()
	.instructions( "You are a calculator here to help the user perform arithmetic operations. You must use the provided tools before answering." )
	.maxTokens( 1024 )
	.maxTurns( 2 )
	.tool( "add", "Add x and y", xy, function( x, y ) { return arguments.x + arguments.y; } )
	.tool( "subtract", "Subtract y from x", xy, function( x, y ) { return arguments.x - arguments.y; } );

say( calculator.run( "Calculate 2 - 5." ).text );
</cfscript>
