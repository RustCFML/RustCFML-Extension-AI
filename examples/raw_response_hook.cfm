<cfscript>
/**
 * Provider-specific fields of each reply, read from a hook: OpenAI's
 * system_fingerprint and service_tier, on a blocking and a streamed run.
 * Mirrors Rig's crates/rig-agent/examples/raw_response_hook. The response
 * hook gets each call's raw reply; another provider's simply lacks the keys.
 */
include "_provider.cfm";

streamed = false;
answerer = model.agent()
	.instructions( "Answer in one short sentence." )
	.on( "response", function( e ) {
		var raw = isStruct( e.raw ) ? e.raw : {};
		say( "  streamed #streamed# · id #raw.id ?: '(none)'# · system_fingerprint #raw.system_fingerprint ?: '(none)'# · service_tier #raw.service_tier ?: '(none)'#" );
	} );

say( "blocking:" );
r = answerer.run( "What does a system fingerprint identify?", { raw = true } );
say( "  => " & r.text );
say( "  call recorded raw: " & left( serializeJSON( r.raw ), 300 ) );

say( chr( 10 ) & "streaming:" );
streamed = true;
r = answerer.stream( "What does a system fingerprint identify?", function( fragment ) {} );
say( "  => " & r.text );
</cfscript>
