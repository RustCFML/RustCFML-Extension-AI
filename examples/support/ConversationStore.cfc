/**
 * Conversations kept by id, in memory or as JSON files in a directory: the
 * shape of Rig's rig-memory stores. A run's new messages are appended in
 * one go, and only if the log is still the length it was when loaded, so
 * two writers cannot silently interleave (Rig's SessionError::Changed).
 */
component {

	/**
	 * @directory where to keep one JSON file per conversation; empty keeps them in memory
	 */
	public function init( string directory = "" ) {
		variables.directory = arguments.directory;
		variables.memory = {};
		if ( len( variables.directory ) && !directoryExists( variables.directory ) ) {
			directoryCreate( variables.directory );
		}
		return this;
	}

	/** The conversation's messages, [] when it is new. */
	public array function load( required string id ) {
		if ( !len( variables.directory ) ) {
			return duplicate( variables.memory[ arguments.id ] ?: [] );
		}
		var file = path( arguments.id );
		return fileExists( file ) ? deserializeJSON( fileRead( file ) ) : [];
	}

	/**
	 * Append the messages a run added: the run's whole history minus the
	 * `loadedCount` it started from.
	 */
	public function append( required string id, required numeric loadedCount, required array messages ) {
		var current = load( arguments.id );
		if ( arrayLen( current ) != arguments.loadedCount ) {
			throw( type = "ConversationStore.changed",
				message = "conversation [#arguments.id#] changed since it was loaded (#arrayLen( current )# messages, not #arguments.loadedCount#)" );
		}
		for ( var i = arguments.loadedCount + 1; i <= arrayLen( arguments.messages ); i++ ) {
			arrayAppend( current, arguments.messages[ i ] );
		}
		if ( len( variables.directory ) ) {
			fileWrite( path( arguments.id ), serializeJSON( current ) );
		} else {
			variables.memory[ arguments.id ] = current;
		}
		return this;
	}

	private string function path( required string id ) {
		return variables.directory & "/" & reReplace( arguments.id, "[^A-Za-z0-9_-]", "_", "all" ) & ".json";
	}

}
