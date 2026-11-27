<cfscript>
/**
 * Capping a run's tokens and tool calls.
 * Mirrors Rig's crates/rig-agent/examples/run_budget, first as Rig writes
 * it, with hooks keeping counts in the run's own struct (so every run starts
 * from zero), then with the extension's built-in budget().
 */
include "_provider.cfm";

runBudget = function( required numeric maxTokens, required numeric maxToolCalls ) {
	var tokenCap = arguments.maxTokens;
	var callCap = arguments.maxToolCalls;
	return {
		// Count every model response.
		response = function( e, run ) {
			run.tokens = ( run.tokens ?: 0 ) + ( e.usage.totalTokens ?: e.usage.inputTokens + e.usage.outputTokens );
		},
		// Before every model call: the call that crossed the budget was the overshoot.
		request = function( e, run ) {
			if ( ( run.tokens ?: 0 ) >= tokenCap ) {
				return { stop = "token budget: #run.tokens# of #tokenCap# used" };
			}
		},
		// Skip tool calls past the cap, so the model answers with what it has.
		toolCall = function( e, run ) {
			run.toolCalls = ( run.toolCalls ?: 0 ) + 1;
			if ( run.toolCalls > callCap ) {
				return { deny = "tool-call budget of #callCap# reached" };
			}
		}
	};
};

researcher = model.agent()
	.instructions( "Use the search tool for every question, as many times as the question needs." )
	.maxTurns( 5 )
	.tool( "search", "Search the web", { type = "object", properties = {} }, function() { return "a result"; } );

r = researcher.run( "research the history of the Rust language, one search per decade", { hooks = runBudget( 1000, 10 ) } );
say( "tokens: " & ( r.stopReason == "stopped" ? "the run was cancelled: " & r.stopDetail : "answered " & r.text ) );

r = researcher.run( "search for three things at once, in one turn: rust, cfml and rig", { hooks = runBudget( 100000, 2 ) } );
say( "tool calls: " & r.text );

say( chr( 10 ) & "The same, built in:" );
r = researcher.run( "research the history of the Rust language, one search per decade", { budget = { tokens = 1000, toolCalls = 10 } } );
say( "tokens: stopReason #r.stopReason# #r.stopDetail#" );
r = researcher.run( "search for three things at once, in one turn: rust, cfml and rig", { budget = { toolCalls = 2 } } );
say( "tool calls: " & r.text );
</cfscript>
