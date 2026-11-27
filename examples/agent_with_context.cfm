<cfscript>
/**
 * Small context documents attached to every prompt.
 * Mirrors Rig's examples/agent_with_context (which uses Cohere; any provider works here).
 */
include "_provider.cfm";

definitions = [
	"Definition of a *flurbo*: A flurbo is a green alien that lives on cold planets.",
	"Definition of a *glarb-glarb*: A glarb-glarb is an ancient tool used by the ancestors of the inhabitants of planet Jiro to farm the land.",
	"Definition of a *linglingdong*: A term used by inhabitants of the far side of the moon to describe humans."
];
documents = [];
for ( i = 1; i <= arrayLen( definitions ); i++ ) {
	arrayAppend( documents, { title = "static_doc_#i - 1#", text = definitions[ i ] } );
}

say( model.agent().run( 'What does "glarb-glarb" mean?', { documents = documents } ).text );
</cfscript>
