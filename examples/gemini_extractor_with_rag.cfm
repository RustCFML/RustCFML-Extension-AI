<cfscript>
/**
 * Filling a questionnaire from an applicant's email, with the questions
 * found by vector search and given as context.
 * Mirrors Rig's examples/gemini_extractor_with_rag: Gemini embeddings and
 * chat, an extractor, and dynamic_context(3). Needs GEMINI_API_KEY.
 * RIG_GEMINI_MODEL and RIG_GEMINI_EMBED_MODEL override the models.
 */
include "_provider.cfm";

g = gemini();
if ( isNull( g ) ) {
	skip( "set GEMINI_API_KEY" );
}

questions = [
	{ id = "question_1", text = "Complete name", answer_options = "Open question" },
	{ id = "question_2", text = "Years of experience in the manufacturing industry",
		answer_options = "The answers should be one of the following: Less than 1 year, 1-2 years, 2-5 years, 5-10 years, More than 10 years" },
	{ id = "question_3", text = "Which technical skills do you have related to the job offer?",
		answer_options = "Open question. Examples are: Python, SQL, Excel, Git, CI, PLC/HMI troubleshooting (Siemens/Allen-Bradley basics)" }
];
index = new support.VectorIndex( g.model( envOr( "RIG_GEMINI_EMBED_MODEL", "gemini-embedding-001" ) ) ).addAll( questions.map( function( q ) {
	return { id = q.id, document = q, texts = [ q.id, q.text, q.answer_options ] };
} ) );

responses = {
	type = "object",
	properties = {
		responses = {
			type = "array",
			description = "The list of responses to the questionnaire",
			items = {
				type = "object",
				properties = {
					id = { type = "string", description = "The id of the question you are answering" },
					text = { type = "string", description = "The answer to the question" }
				},
				required = [ "id", "text" ]
			}
		}
	},
	required = [ "responses" ]
};
questionnaire = g.model( envOr( "RIG_GEMINI_MODEL", "gemini-2.5-flash" ) ).agent()
	.instructions( extractorInstructions( "You are a questionnaire assistant provided by the procurement department to assist the user "
		& "in answering the questions. You are provided with the questions and based on the information available, you must answer "
		& "the questions with the right format. Use the answer ID field to map the answer to the right question ID. Answer as much "
		& "as possible without inventing information." ) )
	.output( responses )
	.on( "request", dynamicContext( index, 3 ) );

nl = chr( 10 );
email = "Subject: Application details / quick background" & nl & nl & "Hi Procurement Team," & nl & nl
	& "Thanks for reaching out. Here are a few details about me so you can route my application to the right person." & nl & nl
	& "My full name is John Doe. I've been working in and around manufacturing for about 6 years now (mostly in operations + automation support). "
	& "Over the last couple of roles I've done a bit of everything: supporting production lines, troubleshooting recurring quality issues, "
	& "and helping roll out small process improvements that reduce downtime." & nl & nl
	& "On the technical side, I'm comfortable with Python for data cleanup/automation, SQL for reporting, and I've done some light work "
	& "with PLC/HMI troubleshooting (Siemens/Allen-Bradley basics). I also use Excel heavily (Power Query, pivot tables) and I'm familiar "
	& "with Git and basic CI setups from internal tooling projects." & nl & nl
	& "Unrelated but possibly helpful: I'm based in Montreal, can travel a couple times per quarter, and I'm generally available for "
	& "calls after 2pm ET. I'm also finishing a part-time course in project management this spring." & nl & nl
	& "Also, if you need references, I can share them once you confirm which role this is being matched to." & nl & nl
	& "Best regards," & nl & "John Doe";

for ( answer in questionnaire.run( email ).output.responses ) {
	say( "#answer.id#: #answer.text#" );
}
</cfscript>
