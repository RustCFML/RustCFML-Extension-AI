<cfscript>
/**
 * A streamed run that continues an earlier conversation. As in Rig's example
 * the fragments are not printed; the final answer is.
 * Mirrors Rig's examples/agent_stream_chat.
 */
include "_provider.cfm";

history = [
	{ role = "user", content = "Tell me a joke!" },
	{ role = "assistant", content = "Why did the chicken cross the road?" & chr( 10 ) & chr( 10 ) & "To get to the other side!" }
];

comedian = model.agent()
	.instructions( "You are a comedian here to entertain the user using humour and jokes." );

result = comedian.stream( "Entertain me!", function( fragment ) {}, { messages = history } );
say( result.text );
</cfscript>
