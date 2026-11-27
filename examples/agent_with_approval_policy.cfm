<cfscript>
/**
 * A tool-approval policy with no person in the loop: allow-list a read-only
 * tool, cap transfers, deny everything else (fail closed).
 * Mirrors Rig's examples/agent_with_approval_policy: a toolCall hook sees
 * each call before it runs; a denial is the tool's result, and the model
 * explains the limit.
 */
include "_provider.cfm";

policy = function( call ) {
	if ( call.name == "search_web" ) {
		say( "[policy] auto-approve `search_web` (safe)" );
		return;
	}
	if ( call.name == "transfer_funds" ) {
		if ( !isNumeric( call.args.amount ?: "" ) ) {
			return { deny = "denied by policy: could not read the transfer amount" };
		}
		if ( call.args.amount <= 1000 ) {
			say( "[policy] approve transfer $#call.args.amount# (<= $1000)" );
			return;
		}
		return { deny = "denied by policy: transfers over $1000 require human approval; $#call.args.amount# exceeds the limit" };
	}
	return { deny = "denied by policy: `#call.name#` is not on the approved tool list" };
};

banker = model.agent()
	.instructions( "You are a banking assistant. Use the tools to carry out the user's request. If a tool is denied by policy, explain the limit to the user instead of retrying." )
	.maxTurns( 10 )
	.tool( "search_web", "Search the web for a query (read-only).",
		{ type = "object", properties = { query = { type = "string", description = "Search query" } }, required = [ "query" ] },
		function( query ) {
			say( "   🔎 [search_web] -> " & arguments.query );
			return "top result for '#arguments.query#': $1000 is plenty.";
		} )
	.tool( "transfer_funds", "Transfer funds to an account.",
		{ type = "object", properties = { to = { type = "string", description = "Destination account id" }, amount = { type = "integer", description = "Amount in whole dollars" } }, required = [ "to", "amount" ] },
		function( to, amount ) {
			say( "   🏦 [transfer_funds] -> $#arguments.amount# to #arguments.to#" );
			return "transferred $#arguments.amount# to #arguments.to#";
		} )
	.on( "toolCall", policy );

prompt = "Look up how much I should send, then transfer $5000 to account B-2.";
say( "User: " & prompt );
say( chr( 10 ) & "Final response:" & chr( 10 ) & banker.run( prompt ).text );
</cfscript>
