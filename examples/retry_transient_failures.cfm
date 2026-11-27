<cfscript>
/**
 * Sending a prompt again after a rate limit or a server error, waiting
 * longer each time, and giving up on errors that will not go away.
 * Mirrors Rig's examples/retry_transient_failures. Rig waits as long as the
 * provider's Retry-After asks; the extension's errors carry the status in
 * their message but not that header, so this doubles from one second
 * (1, 2, 4), capped at 60.
 */
include "_provider.cfm";

maxAttempts = 4;
wait = 1000;
answerer = model.agent().instructions( "Answer in one short sentence." );

/** Rig's is_retryable(): 408, 425, 429, 5xx, timeouts and dropped connections. */
retryable = function( required any e ) {
	if ( listFindNoCase( "rig.rateLimit,rig.timeout,rig.connection", e.type ) ) return true;
	var status = reMatch( "HTTP (\d{3})", e.message );
	if ( arrayLen( status ) ) {
		var code = val( listLast( status[ 1 ], " " ) );
		return code == 408 || code == 425 || code >= 500;
	}
	return false;
};

for ( attempt = 1; attempt <= maxAttempts; attempt++ ) {
	try {
		say( answerer.run( "What is a rate limit?" ).text );
		break;
	} catch ( any e ) {
		if ( !retryable( e ) || attempt == maxAttempts || wait > 60000 ) {
			rethrow;
		}
		say( "attempt #attempt# failed: [#e.type#] #left( e.message, 120 )#; retrying in #wait / 1000#s" );
		pause( wait );
		wait *= 2;
	}
}
</cfscript>
