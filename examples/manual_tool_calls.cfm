<cfscript>
/**
 * A tool loop by hand, below the agent: the model asks for tools, this code
 * runs them and sends the results back, until a final answer.
 * Mirrors Rig's examples/manual_tool_calls. chat() returns tool calls
 * without running them, and takes the conversation as messages, tool
 * results included.
 */
include "_provider.cfm";

xy = function( required string xDesc, required string yDesc ) {
	return {
		type = "object",
		properties = { x = { type = "number", description = arguments.xDesc }, y = { type = "number", description = arguments.yDesc } },
		required = [ "x", "y" ]
	};
};
tools = [
	{ name = "add", description = "Add x and y together", parameters = xy( "The first number to add", "The second number to add" ) },
	{ name = "subtract", description = "Subtract y from x (x - y)", parameters = xy( "The number to subtract from", "The number to subtract" ) }
];
run = {
	add = function( x, y ) { return int( arguments.x + arguments.y ); },
	subtract = function( x, y ) { return int( arguments.x - arguments.y ); }
};

system = "You are a calculator. Never do arithmetic from memory. Use the provided tools for every intermediate step. "
	& "You may emit one or multiple tool calls in a single turn. Once all tool results are available, give a short final answer.";
messages = [ { role = "user", content = "Calculate (20 - 5) + (8 - 3). Use tools for each intermediate step before answering." } ];

maxRounds = 8;
for ( round = 1; round <= maxRounds; round++ ) {
	options = { system = system, tools = tools };
	if ( round == 1 ) {
		options.toolChoice = "required";
	}
	reply = model.chat( messages, options );
	if ( !arrayLen( reply.toolCalls ) ) {
		say( chr( 10 ) & "Final answer:" & chr( 10 ) & reply.text );
		abort;
	}
	say( chr( 10 ) & "Round #round#: model requested #arrayLen( reply.toolCalls )# tool call(s)" );
	arrayAppend( messages, reply.message );
	for ( call in reply.toolCalls ) {
		result = run[ call.name ]( argumentCollection = call.args );
		say( "  #call.name#(#serializeJSON( call.args )#) -> #result#" );
		arrayAppend( messages, { role = "tool", toolCallId = call.id, name = call.name, content = toString( result ) } );
	}
}
throw( type = "example.manual", message = "manual tool loop exceeded #maxRounds# rounds" );
</cfscript>
