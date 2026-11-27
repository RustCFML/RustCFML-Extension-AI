<cfscript>
/**
 * Gemini text to speech: one line in one voice to a WAV file, then a
 * two-host script whose audio is joined into one WAV.
 * Mirrors Rig's examples/gemini_text_to_speech: Rig's Gemini speech model,
 * through speak(). Rig builds the two-host request from a typed Script; here
 * the same fields (the annotated turns, the speakers, raw 24 kHz PCM) go in
 * params. Needs GEMINI_API_KEY; RIG_GEMINI_TTS_MODEL and
 * RIG_GEMINI_TTS_MULTI_MODEL override the models.
 */
include "_provider.cfm";

g = gemini();
if ( isNull( g ) ) {
	skip( "set GEMINI_API_KEY" );
}

/** Little-endian bytes of an integer, as hex. */
le = function( required numeric n, required numeric bytes ) {
	var hex = "";
	var v = arguments.n;
	for ( var i = 1; i <= arguments.bytes; i++ ) {
		hex &= right( "0" & formatBaseN( v mod 256, 16 ), 2 );
		v = int( v / 256 );
	}
	return hex;
};
/** A WAV file around 16-bit PCM. */
wav = function( required binary pcm, numeric rate = 24000, numeric channels = 1 ) {
	var n = arrayLen( arguments.pcm );
	var head = binaryEncode( charsetDecode( "RIFF", "us-ascii" ), "hex" ) & le( 36 + n, 4 )
		& binaryEncode( charsetDecode( "WAVEfmt ", "us-ascii" ), "hex" ) & le( 16, 4 ) & le( 1, 2 ) & le( arguments.channels, 2 )
		& le( arguments.rate, 4 ) & le( arguments.rate * arguments.channels * 2, 4 ) & le( arguments.channels * 2, 2 ) & le( 16, 2 )
		& binaryEncode( charsetDecode( "data", "us-ascii" ), "hex" ) & le( n, 4 );
	return binaryDecode( head & binaryEncode( arguments.pcm, "hex" ), "hex" );
};

hello = g.model( envOr( "RIG_GEMINI_TTS_MODEL", "gemini-3.8-flash-lite-tts" ) ).speak( "Have a wonderful day!", { voice = "Kore" } );
file = getTempDirectory() & "rig-gemini-hello.wav";
fileWrite( file, hello.mediaType == "audio/wav" ? hello.audio : wav( hello.audio ) );
say( "Wrote #file# (#hello.bytes# bytes)" );

turn = function( required string speaker, required string style, required string text ) {
	return { type = "text", text = arguments.text, annotations = [ { type = "speech_metadata", speaker = arguments.speaker, style = arguments.style } ] };
};
script = [
	[ turn( "Joe", "upbeat", "Welcome back to the show!" ), turn( "Jane", "warm", "Today we talk about bananas." ) ],
	[ turn( "Joe", "laughing", "<laugh> Of course we do." ), turn( "Jane", "warm", "Let's get started." ) ]
];
podcast = g.model( envOr( "RIG_GEMINI_TTS_MULTI_MODEL", "gemini-3.8-flash-tts" ) );
pcm = "";
for ( part in script ) {
	r = podcast.speak( "two-host script", { voice = "Puck", params = {
		input = [ { type = "user_input", content = part } ],
		generation_config = { speech_config = { speakers = [ { voice = "Puck", speaker = "Joe" }, { voice = "Kore", speaker = "Jane" } ] } },
		response_format = { type = "audio", mime_type = "audio/l16", sample_rate = 24000 }
	} } );
	// Headerless PCM is joined as it is; a WAV reply loses its 44-byte header.
	bytes = r.mediaType == "audio/wav" ? binaryEncode( r.audio, "hex" ).mid( 89, 1e9 ) : binaryEncode( r.audio, "hex" );
	pcm &= bytes;
}
file = getTempDirectory() & "rig-gemini-podcast.wav";
fileWrite( file, wav( binaryDecode( pcm, "hex" ), 24000 ) );
say( "Wrote #file# (24000 Hz)" );
</cfscript>
