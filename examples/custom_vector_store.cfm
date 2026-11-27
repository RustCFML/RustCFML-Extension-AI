<cfscript>
/**
 * Your own vector store behind the index interface: here a MariaDB VECTOR
 * column (MariaDB 11.7+), with embeddings from the extension and the search
 * in the database.
 * Mirrors Rig's examples/custom_vector_store, which implements Rig's
 * VectorStoreIndex on Redis vector sets. Optional: set
 * RIG_VECTOR_DATASOURCE to a datasource name or a URL such as
 * mysql://user:password@localhost:3306/database; without it the example
 * says so and stops.
 */
include "_provider.cfm";

datasource = envOr( "RIG_VECTOR_DATASOURCE" );
if ( !len( datasource ) ) {
	skip( "set RIG_VECTOR_DATASOURCE to a MariaDB 11.7+ datasource name or mysql:// URL" );
}

store = new support.MariaDbVectorStore( embedModel, datasource, envOr( "RIG_VECTOR_TABLE", "rig_vectors" ) ).reset();
documents = [
	{ title = "Rust Programming", content = "Rust is a systems programming language focused on safety and performance." },
	{ title = "Haskell Programming", content = "Haskell is a functional programming language known for its category theory informed abstractions" },
	{ title = "OCaml Programming", content = "OCaml is a functional programming language primarily concerned with pragmatism and systems programming." },
	{ title = "Machine Learning", content = "Machine learning is a subset of AI that enables systems to learn from data." }
];

say( "Adding documents to the MariaDB vector store..." );
items = [];
for ( i = 1; i <= arrayLen( documents ); i++ ) {
	arrayAppend( items, { id = "doc_#i - 1#", document = documents[ i ], texts = documents[ i ].content } );
	say( "  Added: '#documents[ i ].title#'" );
}
store.addAll( items );

query = "What programming language is best for systems programming?";
say( "Query: '#query#'" );
say( "Results:" );
for ( hit in store.topN( query, 2 ) ) {
	say( "  [#numberFormat( hit.score, '0.0000' )#] #hit.id# - '#hit.document.title#'" );
}
say( "Ids only:" );
for ( hit in store.topNIds( query, 2 ) ) {
	say( "  [#numberFormat( hit.score, '0.0000' )#] #hit.id#" );
}
</cfscript>
