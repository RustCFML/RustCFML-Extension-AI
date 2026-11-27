<cfscript>
/**
 * Choosing the tools to offer by vector search: each tool's description is
 * embedded, and before each model call only the tools nearest the prompt
 * are offered.
 * Mirrors Rig's examples/rag_dynamic_tools (retrieved_tools(2, index)): a
 * request hook narrows the tools for that call.
 */
include "_provider.cfm";

calculator = new support.Calculator();
toolIndex = new support.VectorIndex( embedModel ).addAll( [
	{ id = "add", document = "add", texts = "Add x and y together" },
	{ id = "subtract", document = "subtract", texts = "Subtract y from x (i.e.: x - y)" }
] );

retrievedTools = function( required numeric n ) {
	var count = arguments.n;
	return function( e ) {
		var last = e.messages[ arrayLen( e.messages ) ];
		var query = "";
		for ( var i = arrayLen( e.messages ); i >= 1 && !len( query ); i-- ) {
			if ( e.messages[ i ].role == "user" ) query = e.messages[ i ].content;
		}
		return { tools = toolIndex.topN( query, count ).map( function( hit ) { return hit.id; } ) };
	};
};

agent = model.agent()
	.instructions( "You are a calculator here to help the user perform arithmetic operations." )
	.maxTurns( 2 )
	.tools( calculator )
	.on( "request", retrievedTools( 2 ) );

say( agent.run( "Calculate 3 - 7" ).text );
say( agent.run( "Calculate (3 - 7) + 17", { maxTurns = 10 } ).text );
</cfscript>
