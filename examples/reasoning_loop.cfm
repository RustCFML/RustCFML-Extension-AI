<cfscript>
/**
 * Two stages: an extractor breaks a problem into steps, then a tool-using
 * agent carries them out, with the original question as history.
 * Mirrors Rig's examples/reasoning_loop.
 */
include "_provider.cfm";

steps = extractor(
	{ type = "object", properties = { steps = { type = "array", items = { type = "string" } } }, required = [ "steps" ] },
	"You are an assistant that extracts reasoning steps from a given prompt. Do not return text, only return a tool call."
);

executor = model.agent()
	.instructions( "You are an assistant here to help the user select which tool is most appropriate to perform arithmetic operations." & chr( 10 )
		& "Follow these instructions closely." & chr( 10 )
		& "1. Consider the user's request carefully and identify the core elements of the request." & chr( 10 )
		& "2. Select which tool among those made available to you is appropriate given the context." & chr( 10 )
		& "3. This is very important: never perform the operation yourself." & chr( 10 )
		& "4. When you think you've finished calling tools for the operation, present the final result from the series of tool calls you made." )
	.tools( new support.Calculator() )
	.maxTurns( 20 );

prompt = "Calculate ((15 + 25) * (100 - 50)) / (200 / (10 + 10))";
plan = steps.run( prompt ).output.steps;
if ( !arrayLen( plan ) ) {
	say( "No reasoning steps provided." );
	abort;
}
stepsText = "";
for ( i = 1; i <= arrayLen( plan ); i++ ) {
	stepsText &= "Step #i#: #plan[ i ]#" & chr( 10 );
}
say( stepsText );

r = executor.run( stepsText, { messages = [ { role = "user", content = prompt } ] } );
for ( c in r.toolCalls ) {
	say( "  #c.name#( #serializeJSON( c.args )# ) = #c.result#" );
}
say( "Reasoning Agent Chat History: " & r.text );
</cfscript>
