<cfscript>
/**
 * A person approves, denies (with a reason), edits or aborts each tool call
 * before it runs, at the terminal.
 * Mirrors Rig's examples/agent_with_human_in_the_loop: a toolCall hook asks
 * on each call, and its answer is the dispatch decision (run, deny with a
 * reason, run with edited arguments, stop the run).
 */
include "_provider.cfm";

reviewer = function( call ) {
	say( chr( 10 ) & "⏸  #call.name#(#serializeJSON( call.args )#)" );
	var answer = lCase( ask( "   [a]pprove / [d]eny / [e]dit args / a[b]ort run? " ) );
	switch ( answer ) {
		case "a": case "approve":
			return;
		case "d": case "deny": case "n": case "no":
			var why = ask( "   reason: " );
			return { deny = len( why ) ? why : "denied by the human reviewer" };
		case "e": case "edit":
			var edited = ask( "   new arguments as JSON: " );
			if ( isJSON( edited ) && isStruct( deserializeJSON( edited ) ) ) {
				return { args = deserializeJSON( edited ) };
			}
			return { deny = "the reviewer tried to edit the arguments but supplied no valid JSON" };
		case "b": case "abort": case "q": case "quit":
			return { stop = "run aborted by the human reviewer" };
		case "":
			return { stop = "no reviewer input available (stdin closed)" };
		default:
			return { deny = "denied: unrecognized reviewer input '#answer#'" };
	}
};

ops = model.agent()
	.instructions( "You are an operations assistant. Use the available tools to carry out the user's request. Call one tool at a time and wait for its result before the next step." )
	.maxTurns( 10 )
	.tool( "send_email", "Send an email to a recipient.",
		{ type = "object", properties = {
			to = { type = "string", description = "Recipient email address" },
			subject = { type = "string", description = "Email subject line" },
			body = { type = "string", description = "Email body" }
		}, required = [ "to", "subject", "body" ] },
		function( to, subject, body ) {
			say( "   ✉️  [send_email] to #arguments.to#: #arguments.subject# (#len( arguments.body )# chars)" );
			return "email sent to " & arguments.to;
		} )
	.tool( "delete_file", "Permanently delete a file at the given path.",
		{ type = "object", properties = { path = { type = "string", description = "Absolute path of the file to delete" } }, required = [ "path" ] },
		function( path ) {
			say( "   🗑  [delete_file] " & arguments.path );
			return "deleted " & arguments.path;
		} )
	.on( "toolCall", reviewer );

r = ops.run( "Email alice@example.com a reminder that the budget review is at 3pm, then delete the stale file /tmp/old_report.csv." );
if ( r.stopReason == "stopped" ) {
	say( chr( 10 ) & "Run stopped: " & r.stopDetail );
} else {
	say( chr( 10 ) & "Final response:" & chr( 10 ) & r.text );
}
</cfscript>
