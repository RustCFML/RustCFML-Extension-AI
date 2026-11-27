<cfscript>
/**
 * A streamed, tool-using run that prints each model call's token usage as
 * well as the run's total.
 * Mirrors Rig's examples/openai_streaming_per_call_usage: the response hook
 * carries each call's usage, and turnUsage keeps them on the result.
 */
include "_provider.cfm";

reported = function( u ) {
	return u.inputTokens + u.outputTokens + u.totalTokens > 0
		? "input_tokens=#u.inputTokens#, output_tokens=#u.outputTokens#, total_tokens=#u.totalTokens#"
		: "not reported";
};

releaseBot = model.agent()
	.maxTokens( 512 )
	.maxTurns( 4 )
	.instructions( "You are a concise release assistant. The user will ask about an internal ticket. Call `lookup_project_status` "
		& "exactly once before answering. After the tool result is available, answer directly and do not call another tool." )
	.tool( "lookup_project_status", "Look up the current status for an internal project ticket.",
		{ type = "object", properties = { ticket = { type = "string", description = "The internal project ticket to look up" } }, required = [ "ticket" ] },
		function( ticket ) { return "#arguments.ticket# is approved for release after the final usage metrics check."; } )
	.on( "toolCallEnd", function( e ) { say( chr( 10 ) & "model requested tool: " & e.name ); } )
	.on( "toolCall", function( e ) { say( "rig committed tool execution: " & e.name ); } )
	.on( "toolResult", function( e ) { say( "tool result sent back to model" ); } )
	.on( "response", function( e ) { say( chr( 10 ) & "completion call #e.turn - 1# usage: " & reported( e.usage ) ); } );

r = releaseBot.stream( "Check ticket RIG-usage-42 and summarize the result in one sentence.", function( fragment ) {
	writeOutput( fragment );
} );
say();
say( "final response: " & r.text );
say( "aggregate agent usage: " & reported( r.usage ) );
last = r.turnUsage[ arrayLen( r.turnUsage ) ];
say( "final completion call usage: " & reported( last ) );
say( "final prompt/context token length: " & last.inputTokens );
</cfscript>
