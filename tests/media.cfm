<cfinclude template="support/assert.cfm">
<cfscript>
writeOutput( "transcription, images, speech, files and loaders" & chr(10) );

here = getDirectoryFromPath( getCurrentTemplatePath() );
gem = function() {
	return AI( "gemini", { apiKey = "test-key", baseUrl = BASE, timeout = 10000 } );
};

check( "transcribe() uploads a file and returns its text", function() {
	var r = fake().model( "whisper-1" ).transcribe( here & "support/hello.wav", { language = "en" } );
	truthy( findNoCase( "transcript of hello.wav", r.text ), r.text );
	truthy( findNoCase( "in en", r.text ), "language reached the form: " & r.text );
} );

check( "transcribe() takes binary too, and verbose segments through params", function() {
	var audio = fileReadBinary( here & "support/hello.wav" );
	var r = fake().model( "whisper-1" ).transcribe( audio, { params = { response_format = "verbose_json" } } );
	truthy( findNoCase( "audio.wav", r.text ), "a name from the bytes: " & r.text );
	eq( arrayLen( r.segments ), 1, "segments" );
	eq( r.duration, 1.5, "duration" );
} );

check( "generateImage() returns the image as binary with its media type", function() {
	var r = fake().model( "gpt-image-1" ).generateImage( "a banana", { size = "1024x1024" } );
	eq( r.mediaType, "image/png", "mediaType" );
	truthy( isBinary( r.image ) && arrayLen( r.image ) == r.bytes, "binary" );
} );

check( "speak() returns audio as binary", function() {
	var r = fake().model( "tts-1" ).speak( "Have a wonderful day!", { voice = "alloy" } );
	eq( r.mediaType, "audio/wav", "mediaType" );
	truthy( r.bytes > 44, "bytes" );
} );

check( "Gemini: images and transcription over generateContent, speech over interactions", function() {
	var img = gem().model( "gemini-image" ).generateImage( "a banana", { width = 16, height = 9 } );
	eq( img.mediaType, "image/png", "image" );
	var t = gem().model( "gemini-flash" ).transcribe( here & "support/hello.wav" );
	truthy( findNoCase( "audio/", t.text ), t.text );
	var s = gem().model( "gemini-tts" ).speak( "Hello", { voice = "Kore" } );
	eq( s.mediaType, "audio/wav", "speech" );
} );

check( "Anthropic has no media endpoints and says so", function() {
	raises( "rig.request", function() {
		AI( "anthropic", { apiKey = "k", baseUrl = BASE } ).model( "x" ).speak( "hi" );
	} );
} );

check( "files reach Gemini as file parts, with their own params", function() {
	var r = gem().model( "gemini-flash" ).chat( "[[parts]] summarise", {
		files = [ { url = "https://www.youtube.com/watch?v=emtHJIxLwEc", params = { videoMetadata = { fps = 0.2 } } } ]
	} );
	truthy( findNoCase( "fileData", r.text ) && findNoCase( "youtube", r.text ), r.text );
	truthy( findNoCase( "0.2", r.text ), "the part's params: " & r.text );
} );

check( "files survive a stored conversation", function() {
	var r = fake().model( "fake-chat" ).agent().run( "look", { files = [ { url = "https://example.com/a.pdf", mediaType = "application/pdf" } ] } );
	var back = deserializeJSON( serializeJSON( r.messages ) );
	eq( back[1].files[1].url, "https://example.com/a.pdf", "kept" );
} );

check( "rigLoad() reads a PDF's text, page by page", function() {
	var docs = rigLoad( here & "support/two-pages.pdf" );
	eq( arrayLen( docs ), 1, "one file" );
	eq( docs[1].name, "two-pages.pdf", "name" );
	eq( arrayLen( docs[1].pages ), 2, "two pages" );
	truthy( findNoCase( "first page", docs[1].pages[1] ), docs[1].pages[1] );
	truthy( findNoCase( "second page", docs[1].pages[2] ), docs[1].pages[2] );
	truthy( findNoCase( "second page", docs[1].text ), "text joins the pages" );
} );

check( "rigLoad() takes a glob, reads text files as they are, and can skip what it cannot read", function() {
	var docs = rigLoad( here & "support/*.cfc" );
	truthy( arrayLen( docs ) >= 1, "found" );
	truthy( findNoCase( "component", docs[1].text ), "text" );
	eq( arrayLen( docs[1].pages ), 0, "no pages for a text file" );
	raises( "rig.request", function() { rigLoad( here & "support/hello.wav" ); } );
	eq( arrayLen( rigLoad( here & "support/hello.wav", { ignoreErrors = true } ) ), 0, "skipped" );
} );

finish();
</cfscript>
