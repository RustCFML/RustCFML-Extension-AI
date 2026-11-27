<cfinclude template="support/assert.cfm">
<cfscript>
writeOutput( "resume and approvals" & chr(10) );

check( "messages survive serializeJSON and resume() continues from them", function() {
	var agent = fake().model( "fake-chat" ).agent();
	var first = agent.run( "[[recall]] remember me" );
	eq( arrayLen( first.messages ), 2, "user + assistant" );
	var stored = serializeJSON( first.messages );
	var r = agent.resume( deserializeJSON( stored ), "and now?" );
	eq( r.text, "history: 3 messages; first: [[recall]] remember me", "the server saw the history" );
	eq( arrayLen( r.messages ), 4, "two turns" );
	var r2 = agent.resume( stored, "the JSON text works too" );
	eq( arrayLen( r2.messages ), 4, "from the JSON string" );
} );

check( "a tool conversation resumes, tool calls and results included", function() {
	var agent = fake().model( "fake-chat" ).agent()
		.tool( "weather", "w", { type = "object", properties = { city = { type = "string" } } }, function( city ) { return "fog"; } );
	var first = agent.run( "[[call:weather:{""city"":""Hull""}]]" );
	eq( arrayLen( first.messages ), 4, "user, call, result, answer" );
	eq( first.messages[2].toolCalls[1].name, "weather", "the call is kept" );
	eq( first.messages[3].role, "tool", "the result is kept" );
	var again = agent.resume( deserializeJSON( serializeJSON( first.messages ) ), "thanks" );
	eq( again.text, "Results: fog", "the replayed history is valid" );
} );

check( "a run() can start from messages too", function() {
	var r = fake().model( "fake-chat" ).agent().run( "third", { messages = [
		{ role = "user", content = "[[recall]] first" }, { role = "assistant", content = "second" }
	] } );
	eq( r.text, "history: 3 messages; first: [[recall]] first", "text" );
} );

approvalAgent = function( any log ) {
	return fake().model( "fake-chat" ).agent().tool(
		"transfer", "Move money",
		{ type = "object", properties = { amount = { type = "number" } } },
		{ handler = function( amount ) { arrayAppend( log, arguments.amount ); return "sent " & arguments.amount; }, needsApproval = true }
	);
};

check( "a tool that needs approval stops the run before it executes", function() {
	var log = [];
	var r = approvalAgent( log ).run( "[[call:transfer:{""amount"":100}]]" );
	eq( r.stopReason, "approval", "stopReason" );
	eq( r.pending[1].name, "transfer", "pending" );
	eq( r.pending[1].args.amount, 100, "pending args" );
	eq( arrayLen( log ), 0, "nothing ran" );
} );

check( "approving in a later request runs the tool and finishes", function() {
	var log = [];
	var paused = approvalAgent( log ).run( "[[call:transfer:{""amount"":100}]]" );
	// A later request, with only the stored messages and a fresh agent:
	var stored = serializeJSON( paused.messages );
	var r = approvalAgent( log ).resume( stored, { approve = [ paused.pending[1].id ] } );
	eq( r.stopReason, "complete", "stopReason" );
	eq( r.text, "Results: sent 100", "text" );
	eq( arrayToList( log ), "100", "ran once" );
} );

check( "denying answers the call with the reason and the model carries on", function() {
	var log = [];
	var paused = approvalAgent( log ).run( "[[call:transfer:{""amount"":5}]]" );
	var r = approvalAgent( log ).resume( paused.messages, { deny = true, reason = "Over the limit." } );
	eq( r.text, "Results: Over the limit.", "text" );
	eq( arrayLen( log ), 0, "nothing ran" );
	truthy( r.toolCalls[1].isError, "recorded as an error" );
} );

check( "approve = true approves every pending call", function() {
	var log = [];
	var paused = approvalAgent( log ).run( "[[call:transfer:{""amount"":1}]] [[call:transfer:{""amount"":2}]]" );
	var r = approvalAgent( log ).resume( paused.messages, { approve = true } );
	eq( arrayToList( log ), "1,2", "both ran" );
	eq( r.text, "Results: sent 1 | sent 2", "text" );
} );

check( "a bad message is reported by position", function() {
	var msg = raises( "Expression", function() {
		fake().model( "fake-chat" ).agent().resume( [ { role = "user", content = "x" }, { role = "narrator", content = "y" } ], "z" );
	} );
	truthy( findNoCase( "message 2", msg ) && findNoCase( "narrator", msg ), msg );
} );

finish();
</cfscript>
