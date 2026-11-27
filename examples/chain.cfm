<cfscript>
/**
 * Retrieval before the prompt: look a definition up by vector search, put
 * it in the prompt, then ask. If the lookup fails, ask without it.
 * Mirrors Rig's examples/chain (an EmbeddingsBuilder, an in-memory store and
 * a lookup in front of the agent).
 */
include "_provider.cfm";

definitions = [
	"Definition of a *flurbo*: A flurbo is a green alien that lives on cold planets",
	"Definition of a *glarb-glarb*: A glarb-glarb is an ancient tool used by the ancestors of the inhabitants of planet Jiro to farm the land.",
	"Definition of a *linglingdong*: A term used by inhabitants of the far side of the moon to describe humans."
];
index = new support.VectorIndex( embedModel );
items = [];
for ( i = 1; i <= arrayLen( definitions ); i++ ) {
	arrayAppend( items, { id = "doc#i - 1#", document = definitions[ i ], texts = definitions[ i ] } );
}
index.addAll( items );

dictionary = model.agent()
	.instructions( "You are a dictionary assistant here to help the user understand non-standard words." );

query = 'What does "glarb-glarb" mean?';
try {
	found = index.topN( query, 1 ).map( function( hit ) { return hit.document; } );
	prompt = "Non standard word definitions:" & chr( 10 ) & arrayToList( found, chr( 10 ) ) & chr( 10 ) & chr( 10 ) & query;
} catch ( any e ) {
	say( "Lookup failed: #e.message#. Prompting without retrieved context." );
	prompt = query;
}
say( dictionary.run( prompt ).text );
</cfscript>
