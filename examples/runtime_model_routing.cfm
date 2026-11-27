<cfscript>
/**
 * One run, two models: a fast model gathers with a tool, a strong model
 * writes the answer from the same conversation.
 * Mirrors Rig's crates/rig-agent/examples/runtime_model_routing: a request
 * hook picks the model for each call. RIG_FAST_MODEL and RIG_STRONG_MODEL
 * name them (default: RIG_MODEL for both); any AIModel works, from any
 * provider.
 */
include "_provider.cfm";

fast = modelNamed( envOr( "RIG_FAST_MODEL", rig.model ) );
strong = modelNamed( envOr( "RIG_STRONG_MODEL", rig.model ) );

researcher = fast.agent()
	.tool( "search", "Return deterministic research evidence",
		{ type = "object", properties = { query = { type = "string" } }, required = [ "query" ] },
		function( query ) { return "evidence for " & arguments.query; } )
	.on( "request", function( e ) { return { model = e.turn == 1 ? fast : strong }; } )
	.on( "response", function( e ) { say( "  turn #e.turn# answered by #e.model ?: '?'#" ); } );

r = researcher.run( "Research this, then synthesize a careful answer", { maxTurns = 2 } );
say( r.text );
</cfscript>
