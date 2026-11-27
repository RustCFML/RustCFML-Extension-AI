<cfscript>
/**
 * Typed extraction: a Person record out of free text, and the tokens it used.
 * Mirrors Rig's examples/extractor (ExtractorBuilder<Person>).
 */
include "_provider.cfm";

person = {
	type = "object",
	properties = {
		first_name = { type = [ "string", "null" ], description = "The person's first name, if provided (null otherwise)" },
		last_name  = { type = [ "string", "null" ], description = "The person's last name, if provided (null otherwise)" },
		job        = { type = [ "string", "null" ], description = "The person's job, if provided (null otherwise)" }
	},
	required = [ "first_name", "last_name", "job" ]
};

extract = extractor( person );

say( "Extracting from: Hello my name is John Doe! I am a software engineer." );
show( extract.run( "Hello my name is John Doe! I am a software engineer." ).output );

r = extract.run( "Jane Smith is a data scientist." );
say( "Extracting from: Jane Smith is a data scientist." );
show( r.output );
say( "total tokens: " & r.usage.totalTokens );
</cfscript>
