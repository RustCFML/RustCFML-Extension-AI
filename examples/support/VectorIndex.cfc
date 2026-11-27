/**
 * An in-memory vector index: Rig's InMemoryVectorStore, in CFML.
 *
 * Documents are embedded through the extension and searched by cosine
 * similarity here, so no external store is needed. A document may have
 * several texts (Rig's #[embed] on a Vec<String>): each is embedded, and the
 * document scores as its best match, as Rig scores it.
 *
 * The same three methods are what custom_vector_store's MariaDB store
 * implements, so either can stand behind the examples that search.
 */
component {

	/**
	 * @embedModel An AIModel that embeds: AI( … ).model( "text-embedding-3-small" )
	 */
	public function init( required any embedModel ) {
		variables.embedModel = arguments.embedModel;
		variables.entries = [];
		return this;
	}

	/**
	 * Add documents in one embedding call.
	 * @items [ { id, document, texts } ]: texts is a string or an array of strings
	 */
	public function addAll( required array items ) {
		var texts = [];
		var owners = [];
		for ( var item in arguments.items ) {
			var these = isArray( item.texts ) ? item.texts : [ item.texts ];
			for ( var t in these ) {
				arrayAppend( texts, t );
				arrayAppend( owners, item );
			}
		}
		if ( !arrayLen( texts ) ) {
			return this;
		}
		var vectors = variables.embedModel.embed( texts );
		var byId = {};
		for ( var i = 1; i <= arrayLen( texts ); i++ ) {
			var owner = owners[ i ];
			if ( !structKeyExists( byId, owner.id ) ) {
				byId[ owner.id ] = { id = owner.id, document = owner.document, vectors = [] };
				arrayAppend( variables.entries, byId[ owner.id ] );
			}
			arrayAppend( byId[ owner.id ].vectors, normalise( vectors[ i ] ) );
		}
		return this;
	}

	public function add( required string id, required any document, required any texts ) {
		return addAll( [ { id = arguments.id, document = arguments.document, texts = arguments.texts } ] );
	}

	/**
	 * The n documents nearest the query: [ { score, id, document } ], best first.
	 * @threshold drop matches scoring below this
	 */
	public array function topN( required string query, numeric n = 1, numeric threshold = -1 ) {
		var q = normalise( variables.embedModel.embed( arguments.query ) );
		var scored = [];
		for ( var e in variables.entries ) {
			var best = -2;
			for ( var v in e.vectors ) {
				best = max( best, dot( q, v ) );
			}
			if ( best >= arguments.threshold ) {
				arrayAppend( scored, { score = best, id = e.id, document = e.document } );
			}
		}
		arraySort( scored, function( a, b ) {
			return a.score == b.score ? 0 : ( a.score > b.score ? -1 : 1 );
		} );
		return arraySlice( scored, 1, min( arguments.n, arrayLen( scored ) ) );
	}

	/** The same, ids only: [ { score, id } ]. */
	public array function topNIds( required string query, numeric n = 1 ) {
		return topN( arguments.query, arguments.n ).map( function( r ) {
			return { score = r.score, id = r.id };
		} );
	}

	public numeric function size() {
		return arrayLen( variables.entries );
	}

	private array function normalise( required array v ) {
		var norm = sqr( dot( arguments.v, arguments.v ) );
		if ( norm == 0 ) {
			return arguments.v;
		}
		return arguments.v.map( function( x ) { return x / norm; } );
	}

	private numeric function dot( required array a, required array b ) {
		var s = 0;
		var n = min( arrayLen( arguments.a ), arrayLen( arguments.b ) );
		for ( var i = 1; i <= n; i++ ) {
			s += arguments.a[ i ] * arguments.b[ i ];
		}
		return s;
	}

}
