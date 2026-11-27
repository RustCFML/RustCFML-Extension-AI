/**
 * A vector store on a MariaDB VECTOR column (MariaDB 11.7 or newer), with the
 * same addAll / topN / topNIds methods as VectorIndex.cfc. It is what Rig's
 * custom_vector_store example builds on Redis: your own backend behind the
 * index interface.
 *
 * Embeddings come from the extension; the search is the database's:
 * VEC_DISTANCE_COSINE over a vector index, and score = 1 - distance.
 */
component {

	/**
	 * @embedModel An AIModel that embeds
	 * @datasource A datasource name, or a URL such as mysql://user:pass@host:3306/db
	 * @table The table to keep vectors in; created if it is missing
	 */
	public function init( required any embedModel, required string datasource, string table = "rig_vectors" ) {
		variables.embedModel = arguments.embedModel;
		variables.datasource = arguments.datasource;
		if ( !reFind( "^[A-Za-z_][A-Za-z0-9_]*$", arguments.table ) ) {
			throw( type = "Expression", message = "table [#arguments.table#] must be a plain identifier" );
		}
		variables.table = arguments.table;
		variables.dimensions = 0;
		return this;
	}

	/** Start from an empty table. */
	public function reset() {
		run( "DROP TABLE IF EXISTS #variables.table#" );
		variables.dimensions = 0;
		return this;
	}

	/**
	 * @items [ { id, document, texts } ]: the first text is embedded (a VECTOR column holds one per row)
	 */
	public function addAll( required array items ) {
		var texts = arguments.items.map( function( i ) { return isArray( i.texts ) ? i.texts[ 1 ] : i.texts; } );
		var vectors = variables.embedModel.embed( texts );
		ensureTable( arrayLen( vectors[ 1 ] ) );
		for ( var i = 1; i <= arrayLen( arguments.items ); i++ ) {
			run(
				"REPLACE INTO #variables.table# ( id, document, embedding ) VALUES ( ?, ?, VEC_FromText( ? ) )",
				[ arguments.items[ i ].id, serializeJSON( arguments.items[ i ].document ), serializeJSON( vectors[ i ] ) ]
			);
		}
		return this;
	}

	public function add( required string id, required any document, required any texts ) {
		return addAll( [ { id = arguments.id, document = arguments.document, texts = arguments.texts } ] );
	}

	public array function topN( required string query, numeric n = 1 ) {
		var q = serializeJSON( variables.embedModel.embed( arguments.query ) );
		var rows = run(
			"SELECT id, document, VEC_DISTANCE_COSINE( embedding, VEC_FromText( ? ) ) AS distance
			   FROM #variables.table# ORDER BY distance LIMIT #int( arguments.n )#",
			[ q ]
		);
		var out = [];
		for ( var r in rows ) {
			arrayAppend( out, { score = 1 - r.distance, id = r.id, document = deserializeJSON( r.document ) } );
		}
		return out;
	}

	public array function topNIds( required string query, numeric n = 1 ) {
		return topN( arguments.query, arguments.n ).map( function( r ) {
			return { score = r.score, id = r.id };
		} );
	}

	// A table with a vector index allows a primary key of at most 256 bytes,
	// its length prefix included: 63 characters of utf8mb4.
	private function ensureTable( required numeric dims ) {
		if ( variables.dimensions == arguments.dims ) {
			return;
		}
		run( "CREATE TABLE IF NOT EXISTS #variables.table# (
				id VARCHAR(63) NOT NULL PRIMARY KEY,
				document LONGTEXT NOT NULL,
				embedding VECTOR(#int( arguments.dims )#) NOT NULL,
				VECTOR INDEX ( embedding ) DISTANCE = cosine
			)" );
		variables.dimensions = arguments.dims;
	}

	private any function run( required string sql, array params = [] ) {
		return queryExecute( arguments.sql, arguments.params, { datasource = variables.datasource } );
	}

}
