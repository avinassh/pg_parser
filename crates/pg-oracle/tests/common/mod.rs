//! The lines on which PostgreSQL raises the messages these tests see. elog.c
//! reports the file and line of the call, and lines move from one major to
//! the next, so each is a constant per major (decision D74). A constant is
//! named as the site table names the call (`pg_lexer::site`): by its line in
//! the oldest major, PostgreSQL 18; its value is the line in the build's
//! major, as that major's oracle reports it.

#![allow(dead_code)]

/// scan.l.
pub mod scan_l {
    /// `scanner_yyerror`'s "at or near" `ereport`.
    #[cfg(feature = "pg18")]
    pub const L1236: i32 = 1236;
    #[cfg(all(feature = "pg19", not(feature = "pg18")))]
    pub const L1236: i32 = 1211;

    /// `{xeescape}`'s refusal of `\'` under `backslash_quote = off`.
    #[cfg(feature = "pg18")]
    pub const L712: i32 = 712;
    #[cfg(all(feature = "pg19", not(feature = "pg18")))]
    pub const L712: i32 = 690;
}

/// gram.y.
pub mod gram_y {
    /// `OptTemp`'s GLOBAL TEMP warning.
    #[cfg(feature = "pg18")]
    pub const L3762: i32 = 3762;
    #[cfg(all(feature = "pg19", not(feature = "pg18")))]
    pub const L3762: i32 = 3842;

    /// `OptTempTableName`'s GLOBAL TEMP warning.
    #[cfg(feature = "pg18")]
    pub const L13175: i32 = 13175;
    #[cfg(all(feature = "pg19", not(feature = "pg18")))]
    pub const L13175: i32 = 13440;

    /// `insertSelectOptions`' "multiple ORDER BY clauses not allowed".
    #[cfg(feature = "pg18")]
    pub const L19041: i32 = 19041;
    #[cfg(all(feature = "pg19", not(feature = "pg18")))]
    pub const L19041: i32 = 19347;
}

/// mbutils.c.
pub mod mbutils_c {
    /// `report_invalid_encoding_int`'s `ereport`.
    #[cfg(feature = "pg18")]
    pub const L1849: i32 = 1849;
    #[cfg(all(feature = "pg19", not(feature = "pg18")))]
    pub const L1849: i32 = 1850;
}
