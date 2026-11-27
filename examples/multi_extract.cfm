<cfscript>
/**
 * Fan-out extraction: names, topics and sentiment from each of several
 * texts, the three extractions of a text running at once, each retried up
 * to twice.
 * Mirrors Rig's examples/multi_extract (try_join!, retries(2)).
 */
include "_provider.cfm";

names = extractor( { type = "object", properties = { names = { type = "array", items = { type = "string" } } }, required = [ "names" ] },
	"Extract names from the given text." );
topics = extractor( { type = "object", properties = { topics = { type = "array", items = { type = "string" } } }, required = [ "topics" ] },
	"Extract topics from the given text." );
sentiment = extractor( { type = "object", properties = { sentiment = { type = "number" }, confidence = { type = "number" } }, required = [ "sentiment", "confidence" ] },
	"Extract sentiment and confidence from the given text." );

/** Rig's retries(n): try again when the answer does not fit the schema. */
extractWithRetries = function( required any agent, required string text, numeric retries = 2 ) {
	for ( var attempt = 0; attempt <= arguments.retries; attempt++ ) {
		try {
			return arguments.agent.run( arguments.text ).output;
		} catch ( "rig.output" e ) {
			if ( attempt == arguments.retries ) {
				rethrow;
			}
		}
	}
};

inputs = [ "Screw you Putin!", "I love my dog, but I hate my cat.", "I'm going to the store to buy some milk." ];
for ( i = 1; i <= arrayLen( inputs ); i++ ) {
	text = inputs[ i ];
	jobs = [ names, topics, sentiment ].map( function( agent ) {
		var a = arguments.agent;
		return runAsync( function() { return extractWithRetries( a, text ); } );
	} );
	n = jobs[ 1 ].get();
	t = jobs[ 2 ].get();
	s = jobs[ 3 ].get();
	say( "batch item #i - 1#:" );
	say( "Extracted names: " & arrayToList( n.names, ", " ) );
	say( "Extracted topics: " & arrayToList( t.topics, ", " ) );
	say( "Extracted sentiment: #s.sentiment# (#s.confidence#)" );
	say();
}
</cfscript>
