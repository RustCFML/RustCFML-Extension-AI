<cfscript>
/**
 * Routing: a classifier picks a category, and the category picks the next prompt.
 * Mirrors Rig's examples/agent_routing. Rig compares the answer to the
 * category exactly; this finds the category in the answer, so "Sheep." or
 * "**sheep**" route too.
 */
include "_provider.cfm";

router = model.agent()
	.instructions( "Categorize the user's statement as exactly one of: sheep, cow, dog. Return only the category." );

followUps = {
	cow   = "Tell me a fact about the United States of America.",
	sheep = "Calculate 5+5 for me. Return only the number.",
	dog   = "Write me a poem about cashews."
};

answer = router.run( "Sheep can self-medicate" ).text;
say( "Classifier chose: " & trim( answer ) );

category = "";
for ( c in [ "sheep", "cow", "dog" ] ) {
	if ( reFindNoCase( "\b#c#\b", answer ) ) {
		category = c;
		break;
	}
}
if ( !len( category ) ) {
	throw( type = "example.routing", message = "could not process category: " & answer );
}

say( "Follow-up prompt: " & followUps[ category ] );
say( "Response: " & model.agent().run( followUps[ category ] ).text );
</cfscript>
