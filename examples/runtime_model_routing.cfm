<cfscript>
/**
 * One run, two models: a fast model gathers with a tool, a strong model
 * writes the answer from the same conversation.
 * Mirrors Rig's crates/rig-agent/examples/runtime_model_routing: a request
 * hook picks the model for each call. Rig's scripted "fast" model always
 * searches and its "strong" one only writes; real models may do neither, so
 * here the first call must use the tool, the agent is told to answer from
 * the evidence, the search returns a sentence of it (Rig's returns only
 * "evidence for <query>"), the prompt names a topic, and the strong model
 * has up to three turns (Rig's run has two in all) in case it searches again. RIG_FAST_MODEL and
 * RIG_STRONG_MODEL name the models (default: RIG_MODEL for both); any
 * AIModel works, from any provider.
 */
include "_provider.cfm";

fast = modelNamed( envOr( "RIG_FAST_MODEL", rig.model ) );
strong = modelNamed( envOr( "RIG_STRONG_MODEL", rig.model ) );

researcher = fast.agent()
	.instructions( "Gather evidence with the search tool, then write your answer from the evidence you were given, however brief it is." )
	.tool( "search", "Return deterministic research evidence",
		{ type = "object", properties = { query = { type = "string" } }, required = [ "query" ] },
		function( query ) {
			return "evidence for #arguments.query#: runtime model routing sends each model call of one run to a model chosen for "
				& "that call, such as a fast, cheap model to gather with tools and a stronger one to write the answer from the "
				& "shared conversation.";
		} )
	.on( "request", function( e ) {
		return e.turn == 1 ? { model = fast, toolChoice = "required" } : { model = strong };
	} )
	.on( "response", function( e ) { say( "  turn #e.turn# answered by #e.model ?: '?'#" ); } );

r = researcher.run( "Research runtime model routing, then synthesize a careful answer", { maxTurns = 4 } );
say( r.text );
</cfscript>
