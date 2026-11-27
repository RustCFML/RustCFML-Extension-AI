<cfscript>
/**
 * Vector search where documents and the query are embedded separately.
 * Mirrors Rig's examples/vector_search_cohere. Rig asks Cohere for
 * input_type "search_document" for the documents and "search_query" for the
 * query; embed() has no per-call input type, so both are embedded plainly,
 * with whichever embedding provider is configured (Cohere's included, as
 * RIG_EMBED_PROVIDER=cohere).
 */
include "_provider.cfm";

words = [
	{ id = "doc0", word = "flurbo", definitions = [
		"A green alien that lives on cold planets.",
		"A fictional digital currency that originated in the animated series Rick and Morty." ] },
	{ id = "doc1", word = "glarb-glarb", definitions = [
		"An ancient tool used by the ancestors of the inhabitants of planet Jiro to farm the land.",
		"A fictional creature found in the distant, swampy marshlands of the planet Glibbo in the Andromeda galaxy." ] },
	{ id = "doc2", word = "linglingdong", definitions = [
		"A term used by inhabitants of the sombrero galaxy to describe humans.",
		"A rare, mystical instrument crafted by the ancient monks of the Nebulon Mountain Ranges on the planet Quarm." ] }
];
documents = new support.VectorIndex( embedModel ).addAll( words.map( function( w ) {
	return { id = w.id, document = w, texts = w.definitions };
} ) );

say( "Top document matches:" );
for ( hit in documents.topN( "Which instrument is found in the Nebulon Mountain Ranges?", 1 ) ) {
	say( "  score=#numberFormat( hit.score, '0.0000' )# id=#hit.id# word=#hit.document.word#" );
}
</cfscript>
