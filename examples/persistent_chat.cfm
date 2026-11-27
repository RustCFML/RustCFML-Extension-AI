<cfscript>
/**
 * A chat that remembers across restarts: the conversation is saved to a
 * directory after each run, and a new agent on the same store carries on.
 * Mirrors Rig's crates/rig-agent/examples/persistent_chat. Rig also shows
 * the same store reached asynchronously; CFML calls are synchronous, so
 * that half has no counterpart here. RIG_CHAT_DIR sets the directory.
 */
include "_provider.cfm";

dir = envOr( "RIG_CHAT_DIR", getTempDirectory() & "persistent_chat" );
if ( directoryExists( dir ) ) {
	directoryDelete( dir, true );
}
store = new support.ConversationStore( dir );
say( "A local store, in #dir#:" );

chat = function( required any agent, required string prompt ) {
	var history = store.load( "alice" );
	var r = agent.run( arguments.prompt, { messages = history } );
	store.append( "alice", arrayLen( history ), r.messages );
	say( "  user: " & arguments.prompt );
	say( "  agent: " & r.text );
	return r;
};

first = model.agent().instructions( "You are a friendly assistant. Remember what people tell you about themselves." );
chat( first, "Hi, I am Alice." );
chat( first, "Who am I?" );

// A new agent, as after a restart: everything it knows is in the store.
sent = 0;
second = model.agent()
	.instructions( "You are a friendly assistant. Remember what people tell you about themselves." )
	.on( "request", function( e ) { if ( e.turn == 1 ) sent = arrayLen( e.messages ); } );
history = store.load( "alice" );
r = second.run( "Do you remember me?", { messages = history } );
store.append( "alice", arrayLen( history ), r.messages );
say( "  (reloaded: the model was sent #sent# messages, the #arrayLen( history )# kept and the prompt)" );
say( "  agent: " & r.text );
</cfscript>
