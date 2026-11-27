<cfscript>
/**
 * The smallest typed extractor: one sentence into a sentiment enum.
 * Mirrors Rig's examples/sentiment_classifier.
 */
include "_provider.cfm";

documentSentiment = {
	type = "object",
	description = "An enum representing the sentiment of a document",
	properties = {
		sentiment = { type = "string", enum = [ "Positive", "Negative", "Neutral" ], description = "The sentiment of the document" }
	},
	required = [ "sentiment" ]
};

r = extractor( documentSentiment ).run( "I am happy" );
say( "Sentiment: " & r.output.sentiment );
</cfscript>
