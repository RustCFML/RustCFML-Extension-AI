<cfscript>
/**
 * A calculator agent that chains several tool calls over many turns.
 * Mirrors Rig's examples/multi_turn_agent (Anthropic there; any provider here).
 */
include "_provider.cfm";

calculator = model.agent()
	.instructions( "You are an assistant here to help the user select which tool is most appropriate to perform arithmetic operations." & chr( 10 )
		& "Follow these instructions closely." & chr( 10 )
		& "1. Consider the user's request carefully and identify the core elements of the request." & chr( 10 )
		& "2. Select which tool among those made available to you is appropriate given the context." & chr( 10 )
		& "3. This is very important: never perform the operation yourself." )
	.tools( new support.Calculator() )
	.maxTurns( 20 );

for ( prompt in [ "Calculate 5 - 2 = ?. Describe the result to me.", "Calculate (3 + 5) / 9  = ?. Describe the result to me." ] ) {
	r = calculator.run( prompt );
	say( "Calculator agent (#r.turns# turns, #arrayLen( r.toolCalls )# tool calls): " & r.text );
	say();
}
</cfscript>
