<cfscript>
/**
 * Files from disk as an agent's context: a glob loaded with rigLoad(), each
 * file given as a document.
 * Mirrors Rig's examples/agent_with_loaders (FileLoader::with_glob). Rig's
 * glob, examples/*.rs, matches nothing in its own repository; this one
 * loads the agent_with_*.cfm examples beside it.
 */
include "_provider.cfm";

files = rigLoad( examplesDir & "agent_with_*.cfm", { ignoreErrors = true } );
documents = files.map( function( f ) {
	return { title = f.name, text = 'CFML example "#f.name#":' & chr( 10 ) & f.text };
} );
say( "Loaded #arrayLen( documents )# files" );

say( model.agent().run( "Which example builds an agent from files loaded with rigLoad()? Answer with just the file name.",
	{ documents = documents } ).text );
</cfscript>
