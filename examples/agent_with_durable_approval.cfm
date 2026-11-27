<cfscript>
/**
 * Durable approval: a run waiting for approval is saved to a file, read back
 * (as another process, or a later request, would) and continued once a
 * person decides: approve, deny with a reason, edit the arguments, or abort.
 * Mirrors Rig's examples/agent_with_durable_approval. Every tool needs
 * approval, so the run stops with stopReason "approval" before any call
 * runs, and resume() continues it from the stored messages.
 */
include "_provider.cfm";

banker = function() {
	return model.agent()
		.instructions( "You are a banking assistant. Use the tools to carry out the user's request. Call one tool at a time." )
		.maxTurns( 10 )
		.tool( "get_balance", "Get the balance of an account.",
			{ type = "object", properties = { account = { type = "string", description = "Account id" } }, required = [ "account" ] },
			{ handler = function( account ) {
				say( "   💰 [get_balance] -> " & arguments.account );
				return "account #arguments.account# balance: $1000";
			}, needsApproval = true } )
		.tool( "transfer_funds", "Transfer funds to an account.",
			{ type = "object", properties = { to = { type = "string", description = "Destination account id" }, amount = { type = "integer", description = "Amount in whole dollars" } }, required = [ "to", "amount" ] },
			{ handler = function( to, amount ) {
				say( "   🏦 [transfer_funds] -> $#arguments.amount# to #arguments.to#" );
				return "transferred $#arguments.amount# to #arguments.to#";
			}, needsApproval = true } );
};

store = getTempDirectory() & "rig_durable_approval.json";
r = banker().run( "Check the balance of account A-1, then transfer $500 to account B-2." );

while ( r.stopReason == "approval" ) {
	fileWrite( store, serializeJSON( { messages = r.messages, pending = r.pending } ) );
	say( "💾 run suspended to " & store );

	// Later, perhaps in another request: a fresh agent and what was stored.
	saved = deserializeJSON( fileRead( store ) );
	decision = { approve = [], deny = [] };
	edits = {};
	for ( call in saved.pending ) {
		say( "⏸  approval required: #call.name#(#serializeJSON( call.args )#)" );
		answer = lCase( ask( "   [a]pprove / [d]eny / [e]dit args / a[b]ort? " ) );
		if ( answer == "a" ) {
			arrayAppend( decision.approve, call.id );
		} else if ( answer == "e" ) {
			edited = ask( "   new arguments as JSON: " );
			if ( isJSON( edited ) && isStruct( deserializeJSON( edited ) ) ) {
				edits[ call.id ] = deserializeJSON( edited );
			} else {
				arrayAppend( decision.deny, call.id );
				decision.reason = "denied: the reviewer supplied no valid JSON to edit with";
			}
		} else if ( answer == "b" || answer == "" ) {
			fileDelete( store );
			say( "run aborted by the reviewer" );
			abort;
		} else if ( answer == "d" ) {
			arrayAppend( decision.deny, call.id );
			why = ask( "   reason: " );
			decision.reason = len( why ) ? why : "denied by the human reviewer";
		} else {
			arrayAppend( decision.deny, call.id );
			decision.reason = "denied: no clear approval given";
		}
	}
	agent = banker();
	if ( !structIsEmpty( edits ) ) {
		// An edited call runs with the reviewer's arguments.
		agent.on( "toolCall", function( call ) {
			if ( structKeyExists( edits, call.id ) ) return { approve = true, args = edits[ call.id ] };
		} );
	}
	r = agent.resume( saved.messages, decision );
}
if ( fileExists( store ) ) {
	fileDelete( store );
}
say( "✓ " & r.text );
</cfscript>
