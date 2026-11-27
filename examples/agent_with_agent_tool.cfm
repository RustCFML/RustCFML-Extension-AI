<cfscript>
/**
 * An agent that uses another agent as a tool.
 * Mirrors Rig's examples/agent_with_agent_tool (Agent::into_tool()): the
 * sub-agent becomes a tool taking a prompt and returning its answer.
 */
include "_provider.cfm";

xy = function( required string xDesc, required string yDesc ) {
	return {
		type = "object",
		properties = { x = { type = "number", description = arguments.xDesc }, y = { type = "number", description = arguments.yDesc } },
		required = [ "x", "y" ]
	};
};

calculatorPrompt = "You are a calculator here to help the user perform arithmetic operations. Use the tools provided to answer the user's question.";
calculator = model.agent()
	.instructions( calculatorPrompt )
	.maxTokens( 1024 )
	.maxTurns( 2 )
	.tool( "add", "Add x and y together", xy( "The first number to add", "The second number to add" ), function( x, y ) {
		say( "[tool-call] Adding #arguments.x# and #arguments.y#" );
		return arguments.x + arguments.y;
	} )
	.tool( "subtract", "Subtract y from x (i.e.: x - y)", xy( "The number to subtract from", "The number to subtract" ), function( x, y ) {
		say( "[tool-call] Subtracting #arguments.y# from #arguments.x#" );
		return arguments.x - arguments.y;
	} );

// What Rig's into_tool() builds: a tool named for the agent, with a prompt argument.
agentTool = model.agent()
	.instructions( "You are a helpful assistant that can solve problems. Use the tool provided to answer the user's question." )
	.maxTokens( 1024 )
	.maxTurns( 2 )
	.tool( "agent_tool",
		"Prompt a sub-agent to do a task for you." & chr( 10 ) & chr( 10 ) & "Agent name: agent_tool" & chr( 10 )
			& "Agent description: " & chr( 10 ) & "Agent system prompt: " & calculatorPrompt,
		{ type = "object", properties = { prompt = { type = "string", description = "The prompt for the agent to call." } }, required = [ "prompt" ] },
		function( prompt ) { return calculator.run( arguments.prompt ).text; } );

say( "Calculate 2 - 5" );
say( "Agent-using agent: " & agentTool.run( "Calculate 2 - 5" ).text );
</cfscript>
