<cfscript>
/**
 * Chat with a PDF: load its text, cut it into chunks, embed them, and
 * answer each question with the nearest chunk as context. Type "exit" to
 * quit.
 * Mirrors Rig's examples/pdf_agent (PdfFileLoader, chunks of 2000
 * characters, dynamic_context(1) and the CLI chatbot; Ollama there, the
 * configured providers here). RIG_PDF names the file; the default is a
 * short document in examples/data.
 */
include "_provider.cfm";

file = envOr( "RIG_PDF", examplesDir & "data/rig-notes.pdf" );
pages = rigLoad( file );
if ( !arrayLen( pages ) ) {
	throw( type = "example.pdf", message = "no PDF at " & file );
}

/** Words into chunks of at most `size` characters, as Rig's example cuts them. */
chunk = function( required string text, numeric size = 2000 ) {
	var chunks = [];
	var current = "";
	for ( var word in listToArray( arguments.text, " #chr( 9 )##chr( 10 )##chr( 13 )#" ) ) {
		if ( len( current ) + len( word ) + 1 > arguments.size && len( current ) ) {
			arrayAppend( chunks, trim( current ) );
			current = "";
		}
		current &= word & " ";
	}
	if ( len( trim( current ) ) ) {
		arrayAppend( chunks, trim( current ) );
	}
	return chunks;
};
// Rig's example concatenates the pages and chunks the whole text; chunking
// page by page keeps a page's text together, which suits a short document.
chunks = [];
for ( page in pages[ 1 ].pages ) {
	arrayAppend( chunks, chunk( page ), true );
}
if ( !arrayLen( chunks ) ) {
	throw( type = "example.pdf", message = "the PDF has no text to chunk" );
}
say( "Successfully loaded and chunked PDF documents" );

index = new support.VectorIndex( embedModel );
items = [];
for ( i = 1; i <= arrayLen( chunks ); i++ ) {
	arrayAppend( items, { id = "pdf_document_#i - 1#", document = { id = "pdf_document_#i - 1#", content = chunks[ i ] }, texts = chunks[ i ] } );
}
index.addAll( items );
say( "Successfully generated embeddings" );
say( "Successfully created vector store and index" );

reader = model.agent()
	.instructions( "You are a helpful assistant that answers questions based on the provided document context. When answering "
		& "questions, try to synthesize information from multiple chunks if they're related." )
	.maxTurns( 10 )
	.on( "request", dynamicContext( index, 1 ) );

say( "Starting CLI chatbot..." );
history = [];
while ( true ) {
	line = ask( "> " );
	if ( line == "" || line == "exit" ) {
		break;
	}
	r = reader.stream( line, function( fragment ) { writeOutput( fragment ); }, { messages = history } );
	say();
	history = r.messages;
}
</cfscript>
