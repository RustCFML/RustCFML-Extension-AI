<cfscript>
/**
 * When a reply is cut off by the token limit, ask again with a larger one,
 * using only the provider-neutral finish reason.
 * Mirrors Rig's crates/rig-agent/examples/retry_on_truncation: a request
 * hook sets maxTokens for each call from the run's own state, and a
 * response hook doubles it and repeats the call while the reply is
 * truncated. Retries use turns, so maxTurns is 8.
 */
include "_provider.cfm";

growCapOnTruncation = function( numeric start = 8, numeric ceiling = 256 ) {
	var first = arguments.start;
	var top = arguments.ceiling;
	return {
		request = function( e, run ) {
			run.cap = run.cap ?: first;
			return { maxTokens = run.cap };
		},
		response = function( e, run ) {
			say( "  turn #e.turn# · cap #run.cap# · stopped: #e.finishReason#" );
			var truncated = listFindNoCase( "length,content_filter,max_tokens", e.finishReason ) > 0;
			if ( truncated && !arrayLen( e.toolCalls ) && run.cap < top ) {
				run.cap = min( run.cap * 2, top );
				say( "  ↳ truncated with room to grow; retrying at #run.cap#" );
				return { retry = true };
			}
		}
	};
};

writer = model.agent().maxTurns( 8 );
prompt = "In one sentence: why does Rig normalize every provider's stop reason into one vocabulary?";

say( "blocking:" );
say( "  => " & writer.run( prompt, { hooks = growCapOnTruncation() } ).text );

say( "streaming:" );
say( "  => " & writer.stream( prompt, function( fragment ) {}, { hooks = growCapOnTruncation() } ).text );
</cfscript>
