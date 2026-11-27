<cfscript>
/**
 * Embed documents into an in-memory index and query it: the top documents,
 * then the top ids only.
 * Mirrors Rig's examples/vector_search (InMemoryVectorStore, top_n and
 * top_n_ids). Each definition is embedded; a word scores as its best match.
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
index = new support.VectorIndex( embedModel ).addAll( words.map( function( w ) {
	return { id = "dictionary:" & w.id, document = w, texts = w.definitions };
} ) );

query = "I need to buy something in a fictional universe. What type of money can I use for this?";
say( "Top document matches:" );
for ( hit in index.topN( query, 1 ) ) {
	say( "  score=#numberFormat( hit.score, '0.0000' )# id=#hit.id# word=#hit.document.word#" );
}
say( "Top document ids:" );
for ( hit in index.topNIds( query, 1 ) ) {
	say( "  score=#numberFormat( hit.score, '0.0000' )# id=#hit.id#" );
}
</cfscript>
