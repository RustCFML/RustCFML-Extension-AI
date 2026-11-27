<cfscript>
/**
 * Shared by every example: the provider and models, from the environment.
 *
 *   RIG_PROVIDER         "openai-compatible" (default), or a vendor: openai, anthropic, gemini, ollama, …
 *   RIG_BASE_URL         default https://api.openai.com/v1 for openai-compatible; vendors know their own
 *   RIG_API_KEY          default OPENAI_API_KEY for openai-compatible; vendors read their own variable
 *   RIG_MODEL            default gpt-5.4-mini
 *   RIG_EMBED_PROVIDER, RIG_EMBED_BASE_URL, RIG_EMBED_API_KEY
 *                        default to the chat settings above
 *   RIG_EMBED_MODEL      default text-embedding-3-small
 *   RIG_TIMEOUT          milliseconds per call, default 120000
 *
 * Examples that need Gemini itself (the gemini_* ones) use GEMINI_API_KEY,
 * and GEMINI_BASE_URL when set. RIG_EXAMPLE_FAST=1 skips the pauses some
 * examples make between steps. Nothing here prints a key.
 */
env = server.system.environment;

function envOr( required string name, string fallback = "" ) {
	return structKeyExists( env, arguments.name ) && len( env[ arguments.name ] ) ? env[ arguments.name ] : arguments.fallback;
}

/** Options for AI(): only what is set, so a vendor falls back to its own variables. */
function providerOptions( required string provider, string baseUrl = "", string apiKey = "" ) {
	var generic = listFindNoCase( "openai-compatible,compatible,custom,local", arguments.provider ) > 0;
	var o = { timeout = val( envOr( "RIG_TIMEOUT", 120000 ) ) };
	if ( len( arguments.baseUrl ) ) {
		o.baseUrl = arguments.baseUrl;
	} else if ( generic ) {
		o.baseUrl = "https://api.openai.com/v1";
	}
	if ( len( arguments.apiKey ) ) {
		o.apiKey = arguments.apiKey;
	} else if ( generic && len( envOr( "OPENAI_API_KEY" ) ) ) {
		o.apiKey = envOr( "OPENAI_API_KEY" );
	}
	return o;
}

rig = {
	provider = envOr( "RIG_PROVIDER", "openai-compatible" ),
	baseUrl = envOr( "RIG_BASE_URL" ),
	apiKey = envOr( "RIG_API_KEY" ),
	model = envOr( "RIG_MODEL", "gpt-5.4-mini" )
};
rig.embedProvider = envOr( "RIG_EMBED_PROVIDER", rig.provider );
rig.embedBaseUrl = envOr( "RIG_EMBED_BASE_URL", rig.embedProvider == rig.provider ? rig.baseUrl : "" );
rig.embedApiKey = envOr( "RIG_EMBED_API_KEY", rig.embedProvider == rig.provider ? rig.apiKey : "" );
rig.embedModel = envOr( "RIG_EMBED_MODEL", "text-embedding-3-small" );

/** The chat provider, and its model. */
ai = AI( rig.provider, providerOptions( rig.provider, rig.baseUrl, rig.apiKey ) );
model = ai.model( rig.model );

/** The embedding provider, and its model. */
embedAI = AI( rig.embedProvider, providerOptions( rig.embedProvider, rig.embedBaseUrl, rig.embedApiKey ) );
embedModel = embedAI.model( rig.embedModel );

/** Another model on the chat provider, e.g. for an example that routes between two. */
function modelNamed( required string name, struct options = {} ) {
	return ai.model( arguments.name, arguments.options );
}

/** Gemini itself, or null when there is no GEMINI_API_KEY. */
function gemini() {
	if ( !len( envOr( "GEMINI_API_KEY" ) ) ) {
		return javaCast( "null", "" );
	}
	var o = { timeout = val( envOr( "RIG_TIMEOUT", 120000 ) ) };
	if ( len( envOr( "GEMINI_BASE_URL" ) ) ) {
		o.baseUrl = envOr( "GEMINI_BASE_URL" );
	}
	return AI( "gemini", o );
}

/** Print a line. */
function say( any text = "" ) {
	writeOutput( arguments.text & chr( 10 ) );
}

/** Print a value as indented JSON-ish text, for structured output. */
function show( required any value ) {
	say( serializeJSON( arguments.value ) );
}

/** Stop the example with a note: it needs something that is not configured. */
function skip( required string reason ) {
	say( "skipped: " & arguments.reason );
	abort;
}

/** Wait between steps, as the Rig example does; RIG_EXAMPLE_FAST=1 skips it. */
function pause( required numeric ms ) {
	if ( envOr( "RIG_EXAMPLE_FAST" ) != "1" ) {
		sleep( arguments.ms );
	}
}

/** Read a line from the terminal; "" at the end of input. */
function ask( string prompt = "> " ) {
	writeOutput( arguments.prompt );
	var line = readline();
	return isNull( line ) ? "" : trim( line );
}

/**
 * The prompt Rig's extractors use, with a task appended as Rig's
 * append_preamble() does. Rig's names its `submit` tool; here the answer's
 * shape is the extension's structured output, so the prompt names none.
 */
function extractorInstructions( string extra = "" ) {
	var p = "You are an AI assistant whose purpose is to extract structured data from the provided text." & chr( 10 )
		& "Be sure to fill out every field, even with default values.";
	if ( len( arguments.extra ) ) {
		p &= chr( 10 ) & chr( 10 ) & "=============== ADDITIONAL INSTRUCTIONS ===============" & chr( 10 ) & arguments.extra;
	}
	return p;
}

/** Rig's extractor: one model call whose answer must fit `schema`. */
function extractor( required struct schema, string extra = "" ) {
	return model.agent()
		.instructions( extractorInstructions( arguments.extra ) )
		.output( arguments.schema );
}

/**
 * Rig's dynamic_context( n, index ): a request hook that searches the index
 * before every model call, with the latest user text as the query, and adds
 * the n best documents as context for that call.
 */
function dynamicContext( required any index, numeric n = 1 ) {
	var idx = arguments.index;
	var count = arguments.n;
	return function( e ) {
		var query = "";
		for ( var i = arrayLen( e.messages ); i >= 1 && !len( query ); i-- ) {
			if ( e.messages[ i ].role == "user" ) {
				query = e.messages[ i ].content;
			}
		}
		if ( !len( query ) ) return;
		return { documents = idx.topN( query, count ).map( function( hit ) {
			return { title = hit.id, text = serializeJSON( hit.document ) };
		} ) };
	};
}

/** The directory examples live in, for their data files. */
examplesDir = getDirectoryFromPath( getCurrentTemplatePath() );
</cfscript>