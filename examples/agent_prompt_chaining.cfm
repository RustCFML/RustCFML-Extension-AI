<cfscript>
/**
 * Prompt chaining: one agent's answer is the next agent's prompt.
 * Mirrors Rig's examples/agent_prompt_chaining.
 */
include "_provider.cfm";

rng = model.agent()
	.instructions( "You are a random number generator. Return only a single whole integer that is either 0 or 1." );

adder = model.agent()
	.instructions( "Add 1000 to the number you receive, unless it is 0. Return only the final number." );

seed = trim( rng.run( "Please generate a single whole integer that is 0 or 1" ).text );
say( "First agent returned: " & seed );

say( "Second agent returned: " & adder.run( seed ).text );
</cfscript>
