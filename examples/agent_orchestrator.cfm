<cfscript>
/**
 * Orchestrator-workers: one model splits a task into approaches, workers
 * write each, and a judge picks the best.
 * Mirrors Rig's examples/agent_orchestrator. Rig's judge reuses the
 * classifier's schema; here it has its own (style, response, reasoning).
 */
include "_provider.cfm";

specification = {
	type = "object",
	properties = {
		tasks = {
			type = "array",
			items = {
				type = "object",
				properties = { original_task = { type = "string" }, style = { type = "string" }, guidelines = { type = "string" } },
				required = [ "original_task", "style", "guidelines" ]
			}
		}
	},
	required = [ "tasks" ]
};
classifier = extractor( specification, "Analyze the given task and break it down into 2-3 distinct approaches." & chr( 10 ) & chr( 10 )
	& "Provide an Analysis:" & chr( 10 ) & "Explain your understanding of the task and which variations would be valuable." & chr( 10 )
	& "Focus on how each approach serves different aspects of the task." & chr( 10 ) & chr( 10 )
	& "Along with the analysis, provide 2-3 approaches to tackle the task, each with a brief description:" & chr( 10 ) & chr( 10 )
	& "Formal style: Write technically and precisely, focusing on detailed specifications" & chr( 10 )
	& "Conversational style: Write in a friendly and engaging way that connects with the reader" & chr( 10 )
	& "Hybrid style: Tell a story that includes technical details, combining emotional elements with specifications" & chr( 10 ) & chr( 10 )
	& "Return only JSON output." );

taskResults = {
	type = "object",
	properties = { style = { type = "string" }, response = { type = "string" } },
	required = [ "style", "response" ]
};
worker = extractor( taskResults, "Generate content based on the original task, style, and guidelines." & chr( 10 ) & chr( 10 )
	& "Return only your response and the style you used as a JSON object." );

verdict = {
	type = "object",
	properties = { style = { type = "string" }, response = { type = "string" }, reasoning = { type = "string" } },
	required = [ "style", "response", "reasoning" ]
};
judge = extractor( verdict, "Analyze the given written materials and decide the best one, giving your reasoning." & chr( 10 ) & chr( 10 )
	& "Return the style as well as the corresponding material you have chosen as a JSON object." );

task = "Write a product description for a new eco-friendly water bottle. The target_audience is environmentally conscious millennials and key product features are: plastic-free, insulated, lifetime warranty";

plan = classifier.run( task ).output;
results = [];
for ( t in plan.tasks ) {
	r = worker.run( "Task: #t.original_task#," & chr( 10 ) & "Style: #t.style#," & chr( 10 ) & "Guidelines: #t.guidelines#" ).output;
	say( "Worker (#r.style#): " & left( r.response, 120 ) );
	arrayAppend( results, r );
}
say( "Results:" );
show( judge.run( serializeJSON( results ) ).output );
</cfscript>
