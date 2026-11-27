<cfscript>
/**
 * The smallest useful agent: a system prompt and one prompt.
 * Mirrors Rig's examples/agent.
 */
include "_provider.cfm";

comedian = model.agent()
	.instructions( "You are a comedian here to entertain the user using humour and jokes." );

say( comedian.run( "Entertain me!" ).text );
</cfscript>
