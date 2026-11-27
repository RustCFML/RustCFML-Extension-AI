<cfscript>
/**
 * A terminal chatbot whose tools are chosen for each prompt by embedding
 * search, keeping the conversation between prompts. Type "exit" to quit.
 * Mirrors Rig's examples/calculator_chatbot (retrieved_tools and the CLI
 * chatbot).
 */
include "_provider.cfm";

toolIndex = new support.VectorIndex( embedModel ).addAll( [
	{ id = "add", document = "add", texts = "Add x and y together" },
	{ id = "subtract", document = "subtract", texts = "Subtract y from x (i.e.: x - y)" },
	{ id = "multiply", document = "multiply", texts = "Compute the product of x and y (i.e.: x * y)" },
	{ id = "divide", document = "divide", texts = "Compute the Quotient of x and y (i.e.: x / y). Useful for ratios." }
] );

calculator = model.agent()
	.instructions( "You are an assistant here to help the user select which tool is most appropriate to perform arithmetic operations." & chr( 10 )
		& "Follow these instructions closely." & chr( 10 )
		& "1. Consider the user's request carefully and identify the core elements of the request." & chr( 10 )
		& "2. Select which tool among those made available to you is appropriate given the context." & chr( 10 )
		& "3. This is very important: never perform the operation yourself and never give me the direct result." & chr( 10 )
		& "Always respond with the name of the tool that should be used and the appropriate inputs in the following format:" & chr( 10 )
		& "Tool: <tool name>" & chr( 10 ) & "Inputs: <list of inputs>" )
	.tools( new support.Calculator() )
	.maxTurns( 2 )
	.on( "request", function( e ) {
		var query = "";
		for ( var i = arrayLen( e.messages ); i >= 1 && !len( query ); i-- ) {
			if ( e.messages[ i ].role == "user" ) query = e.messages[ i ].content;
		}
		return { tools = toolIndex.topN( query, 4 ).map( function( hit ) { return hit.id; } ) };
	} );

history = [];
while ( true ) {
	line = ask( "> " );
	if ( line == "" || line == "exit" ) {
		break;
	}
	say( "========================== Response ============================" );
	r = calculator.stream( line, function( fragment ) { writeOutput( fragment ); }, { messages = history } );
	say();
	say( "================================================================" );
	history = r.messages;
}
</cfscript>
