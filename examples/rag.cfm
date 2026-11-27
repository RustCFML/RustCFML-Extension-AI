<cfscript>
/**
 * Retrieval-augmented generation: before each model call, the definition
 * nearest the question is found by vector search and given as context.
 * Mirrors Rig's examples/rag (dynamic_context(1, index)). Each word has two
 * definitions, each embedded, and a word scores as its best match. Rig's
 * `ollama` argument is RIG_PROVIDER / RIG_EMBED_PROVIDER here.
 */
include "_provider.cfm";

words = [
	{ id = "doc0", word = "flurbo", definitions = [
		"1. *flurbo* (name): A flurbo is a green alien that lives on cold planets.",
		"2. *flurbo* (name): A fictional digital currency that originated in the animated series Rick and Morty." ] },
	{ id = "doc1", word = "glarb-glarb", definitions = [
		"1. *glarb-glarb* (noun): A glarb-glarb is an ancient tool used by the ancestors of the inhabitants of planet Jiro to farm the land.",
		"2. *glarb-glarb* (noun): A fictional creature found in the distant, swampy marshlands of the planet Glibbo in the Andromeda galaxy." ] },
	{ id = "doc2", word = "linglingdong", definitions = [
		"1. *linglingdong* (noun): A term used by inhabitants of the far side of the moon to describe humans.",
		"2. *linglingdong* (noun): A rare, mystical instrument crafted by the ancient monks of the Nebulon Mountain Ranges on the planet Quarm." ] }
];
index = new support.VectorIndex( embedModel ).addAll( words.map( function( w ) {
	return { id = w.id, document = w, texts = w.definitions };
} ) );

dictionary = model.agent()
	.instructions( "You are a dictionary assistant here to assist the user in understanding the meaning of words. "
		& "You will find additional non-standard word definitions that could be useful below." )
	.on( "request", dynamicContext( index, 1 ) );

say( dictionary.run( 'What does "glarb-glarb" mean?' ).text );
</cfscript>
