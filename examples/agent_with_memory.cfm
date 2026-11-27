<cfscript>
/**
 * A conversation kept across prompts: load it, run with it as history,
 * append what the run added, save it.
 * Mirrors Rig's examples/agent_with_memory (an in-memory rig-memory store).
 * RIG_STREAM=1 streams each answer, as Rig's --stream does.
 */
include "_provider.cfm";

store = new support.ConversationStore();
assistant = model.agent().instructions( "You are a helpful assistant with persistent memory." );
streaming = envOr( "RIG_STREAM" ) == "1";

prompts = [ "My name is Alice.", "What's my name?" ];
for ( i = 1; i <= arrayLen( prompts ); i++ ) {
	history = store.load( "user-123" );
	if ( streaming ) {
		writeOutput( "turn #i#: " );
		r = assistant.stream( prompts[ i ], function( fragment ) { writeOutput( fragment ); }, { messages = history } );
		say();
	} else {
		r = assistant.run( prompts[ i ], { messages = history } );
		say( "turn #i#: " & r.text );
	}
	store.append( "user-123", arrayLen( history ), r.messages );
}
</cfscript>
