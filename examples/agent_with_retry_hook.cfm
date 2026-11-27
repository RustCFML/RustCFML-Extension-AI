<cfscript>
/**
 * A hook that inspects each finished model turn and retries it: with
 * corrective feedback (the rejected reply stays in the conversation) or by
 * asking again (the reply is discarded), within a per-run retry limit.
 * Mirrors Rig's examples/agent_with_retry_hook. Rig's hook looks for
 * "RETRY:" while its prompt makes the model say "RETRY_POLICY:", so it never
 * fires; this looks for the marker the prompt asks for.
 */
include "_provider.cfm";

retryOnMarker = function( required string marker, required numeric maxRetries, string feedback = "" ) {
	var m = arguments.marker;
	var limit = arguments.maxRetries;
	var fb = arguments.feedback;
	return function( turn, run ) {
		if ( !find( m, turn.text ) ) return;
		run.retries = ( run.retries ?: 0 ) + 1;
		if ( run.retries > limit ) {
			return { stop = "response retry limit (#limit#) exceeded" };
		}
		say( "[turn #turn.turn#] rejected response; retry #run.retries#/#limit#" );
		return { retry = len( fb ) ? fb : true };
	};
};

agent = model.agent()
	.instructions( "Follow this protocol exactly. For the initial request, reply exactly `RETRY_POLICY: incomplete draft`. "
		& "If the latest user message asks you to replace the rejected response, reply exactly `ACCEPTED`." )
	.maxTurns( 2 )
	.on( "response", retryOnMarker( "RETRY_POLICY:", 1, "Replace the rejected response. Reply exactly `ACCEPTED`." ) );

r = agent.run( "Begin the retry-hook demonstration." );
say( "Final response: " & r.text );
say( "Model calls: " & r.turns );
</cfscript>
