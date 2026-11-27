<cfscript>
/**
 * Speech to text: an audio file transcribed by the configured provider, and
 * by Gemini when GEMINI_API_KEY is set.
 * Mirrors Rig's examples/transcription, which tries seven providers; here
 * each is a provider you configure (RIG_PROVIDER, or Gemini). RIG_AUDIO_FILE
 * names the file; without one, a sentence is spoken first with speak()
 * (RIG_TTS_MODEL, default tts-1), and if the provider cannot speak, a short
 * silent clip is used. RIG_TRANSCRIBE_MODEL overrides whisper-1;
 * RIG_TRANSCRIBE_VERBOSE=1 asks for timed segments.
 */
include "_provider.cfm";

file = envOr( "RIG_AUDIO_FILE" );
if ( !len( file ) ) {
	try {
		spoken = ai.model( envOr( "RIG_TTS_MODEL", "tts-1" ) ).speak( "Rig transcribes this sentence from a CFML example.", { voice = "alloy" } );
		file = getTempDirectory() & "rig-transcription-sample." & ( spoken.mediaType == "audio/wav" ? "wav" : "mp3" );
		fileWrite( file, spoken.audio );
	} catch ( any e ) {
		say( "(could not speak a sample: #e.message#; using a silent clip)" );
		file = examplesDir & "data/silence.wav";
	}
}
say( "Transcribing #file#" );

options = {};
if ( envOr( "RIG_TRANSCRIBE_VERBOSE" ) == "1" ) {
	options.params = { response_format = "verbose_json", timestamp_granularities = [ "segment", "word" ] };
}
r = ai.model( envOr( "RIG_TRANSCRIBE_MODEL", "whisper-1" ) ).transcribe( file, options );
say( "#rig.provider#: #r.text#" );
for ( s in r.segments ) {
	say( "  [#numberFormat( s.start, '0.00' )#s - #numberFormat( s.end, '0.00' )#s] speaker #s.speaker ?: '?'#: #s.text#" );
}

g = gemini();
if ( !isNull( g ) ) {
	say( "Gemini: " & g.model( envOr( "RIG_GEMINI_TRANSCRIBE_MODEL", "gemini-3-flash-preview" ) ).transcribe( file ).text );
}
</cfscript>
