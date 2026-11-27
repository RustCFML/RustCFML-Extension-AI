<cfscript>
/**
 * Summarizing a YouTube video with Gemini, sampling it at a custom frame
 * rate.
 * Mirrors Rig's examples/gemini_video_understanding: the video is a file
 * part with its own params (videoMetadata), and the sampling settings are
 * Gemini's generationConfig. Needs GEMINI_API_KEY; RIG_GEMINI_MODEL
 * overrides gemini-2.5-pro (Rig's gemini-2.5-pro-exp-03-25 is retired).
 */
include "_provider.cfm";

g = gemini();
if ( isNull( g ) ) {
	skip( "set GEMINI_API_KEY" );
}
say( "Sending a video-understanding request to Gemini..." );
r = g.model( envOr( "RIG_GEMINI_MODEL", "gemini-2.5-pro" ) ).chat( "Summarize the video.", {
	system = "Be creative and concise. Answer directly and clearly.",
	temperature = 0.5,
	topP = 0.95,
	params = { generationConfig = { candidateCount = 1, topK = 1 } },
	files = [ { url = "https://www.youtube.com/watch?v=emtHJIxLwEc", params = { videoMetadata = { fps = 0.2 } } } ]
} );
say( "Summary:" & chr( 10 ) & r.text );
</cfscript>
