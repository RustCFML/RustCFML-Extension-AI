<cfscript>
/**
 * An agent that uses a translator agent as a tool, in a terminal chat that
 * keeps its history. Type "exit" to quit.
 * Mirrors Rig's examples/multi_agent.
 */
include "_provider.cfm";

translator = model.agent()
	.instructions( "You are a translator assistant that will translate any input text into english. If the text is already in english, "
		& "simply respond with the original text but fix any mistakes (grammar, syntax, etc.)" );

assistant = model.agent()
	.instructions( "You are a helpful assistant that can work with text in any language. When you receive input that is not in English, "
		& "or contains grammatical errors use the translator tool first to ensure proper English, then provide your response. "
		& "Always show both the translated text and your final response." )
	.maxTurns( 2 )
	.tool( "translator", "Translate any text to English. If already in English, fix grammar and syntax issues.",
		{ type = "object", properties = { prompt = { type = "string", description = "The text to translate to English" } }, required = [ "prompt" ] },
		function( prompt ) {
			var text = translator.run( arguments.prompt ).text;
			say( "Translated prompt: " & text );
			return text;
		} );

history = [];
while ( true ) {
	line = ask( "> " );
	if ( line == "" || line == "exit" ) {
		break;
	}
	say( "========================== Response ============================" );
	r = assistant.stream( line, function( fragment ) { writeOutput( fragment ); }, { messages = history } );
	say();
	say( "================================================================" );
	history = r.messages;
}
</cfscript>
