<cfscript>
/**
 * An image from Nano Banana 2, optionally from a reference image, written
 * to a file, with the text the model wrote alongside it.
 * Mirrors Rig's examples/gemini_nanobanana_image_generation: Rig's Gemini
 * image model, through generateImage(). Width 16 by height 9 is the aspect
 * ratio; imageSize and the TEXT modality go in params. Needs
 * GEMINI_API_KEY; RIG_IMAGE names a reference image; RIG_GEMINI_IMAGE_MODEL
 * overrides gemini-3.1-flash-image.
 */
include "_provider.cfm";

g = gemini();
if ( isNull( g ) ) {
	skip( "set GEMINI_API_KEY" );
}
options = {
	width = 16,
	height = 9,
	params = { generationConfig = { responseModalities = [ "TEXT", "IMAGE" ], imageConfig = { imageSize = "1K" } } },
	raw = true
};
reference = envOr( "RIG_IMAGE" );
if ( len( reference ) ) {
	options.images = [ {
		data = toBase64( fileReadBinary( reference ) ),
		mediaType = reFindNoCase( "\.jpe?g$", reference ) ? "image/jpeg" : "image/png"
	} ];
}

r = g.model( envOr( "RIG_GEMINI_IMAGE_MODEL", "gemini-3.1-flash-image" ) )
	.generateImage( "Write one sentence describing a flat icon of a yellow banana on a white background, then generate the icon.", options );

// The text parts the model wrote are in the raw reply; thoughts are skipped.
parts = r.raw.candidates[ 1 ].content.parts ?: [];
for ( p in parts ) {
	if ( structKeyExists( p, "text" ) && !( p.thought ?: false ) ) {
		say( p.text );
	}
}
file = getTempDirectory() & "rig-nanobanana-0." & listLast( r.mediaType, "/" );
fileWrite( file, r.image );
say( "Wrote #file# (#r.bytes# bytes, #r.mediaType#)" );
</cfscript>
