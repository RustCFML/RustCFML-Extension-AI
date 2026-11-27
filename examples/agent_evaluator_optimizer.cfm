<cfscript>
/**
 * Evaluator-optimizer: a generator writes code, an evaluator reviews it, and
 * the feedback goes back to the generator until the review passes.
 * Mirrors Rig's examples/agent_evaluator_optimizer, with a cap of five
 * rounds (Rig has none).
 */
include "_provider.cfm";

task = "Implement a Stack with:" & chr( 10 ) & "1. push(x)" & chr( 10 ) & "2. pop()" & chr( 10 ) & "3. getMin()" & chr( 10 )
	& "All operations should be O(1)." & chr( 10 );

generator = model.agent().instructions( "Your goal is to complete the task based on <user input>. If there are feedback "
	& "from your previous generations, you should reflect on them to improve your solution."
	& chr( 10 ) & chr( 10 ) & "Output your answer concisely in the following format:" & chr( 10 ) & chr( 10 )
	& "Thoughts:" & chr( 10 ) & "[Your understanding of the task and feedback and how you plan to improve]" & chr( 10 ) & chr( 10 )
	& "Response:" & chr( 10 ) & "[Your code implementation here]" );

evaluation = {
	type = "object",
	properties = {
		evaluation_status = { type = "string", enum = [ "Pass", "NeedsImprovement", "Fail" ] },
		feedback = { type = "string" }
	},
	required = [ "evaluation_status", "feedback" ]
};
evaluator = extractor( evaluation, "Evaluate this following code implementation for:" & chr( 10 )
	& "1. code correctness" & chr( 10 ) & "2. time complexity" & chr( 10 ) & "3. style and best practices" & chr( 10 ) & chr( 10 )
	& "You should be evaluating only and not attempting to solve the task." & chr( 10 ) & chr( 10 )
	& "Only output ""PASS"" if all criteria are met and you have no further suggestions for improvements." & chr( 10 ) & chr( 10 )
	& "Provide detailed feedback if there are areas that need improvement. You should specify what needs improvement and why." & chr( 10 ) & chr( 10 )
	& "Only output JSON." );

response = generator.run( task ).text;
for ( round = 1; round <= 5; round++ ) {
	review = evaluator.run( task & chr( 10 ) & chr( 10 ) & response ).output;
	say( "Round #round#: #review.evaluation_status#" );
	if ( review.evaluation_status == "Pass" ) {
		break;
	}
	response = generator.run( task & chr( 10 ) & chr( 10 ) & review.feedback ).text;
}
say( "Response: " & response );
</cfscript>
