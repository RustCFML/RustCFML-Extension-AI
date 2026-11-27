<cfscript>
/**
 * Parallelization: three scorers judge one statement at the same time.
 * Mirrors Rig's examples/agent_parallelization (futures::join!): here each
 * call runs in runAsync(), and a failure in one does not lose the others.
 */
include "_provider.cfm";

documentScore = {
	type = "object",
	properties = { score = { type = "number", description = "The score of the document" } },
	required = [ "score" ]
};
scorer = function( required string quality ) {
	return extractor( documentScore, "Your role is to score a user's statement on how #arguments.quality# it sounds between 0 and 1." );
};
manipulation = scorer( "manipulative" );
depression = scorer( "depressive" );
intelligence = scorer( "intelligent" );

statement = "I hate swimming. The water always gets in my eyes.";
score = function( required any agent ) {
	var a = arguments.agent;
	return runAsync( function() {
		try {
			return a.run( statement ).output.score;
		} catch ( any e ) {
			return "failed: " & e.message;
		}
	} );
};
futures = [ score( manipulation ), score( depression ), score( intelligence ) ];

say( "Original statement: " & statement );
say( "Manipulation sentiment score: " & futures[ 1 ].get() );
say( "Depression sentiment score: " & futures[ 2 ].get() );
say( "Intelligence sentiment score: " & futures[ 3 ].get() );
</cfscript>
