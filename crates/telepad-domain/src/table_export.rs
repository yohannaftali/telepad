//! A table to export (#153) and the formats. Writing them is
//! `telepad_core::table_export`.

/// A table as text: what the user sees in each exported column.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableData {
    /// Shown on top of the PDF and used for the file name.
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Csv,
    Xlsx,
    Pdf,
    /// To the clipboard, not a file.
    Json,
}

/// A PDF with more rows than this asks first (wtbapp: 5000).
pub const PDF_ASK_ABOVE: usize = 5000;

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Xlsx => "xlsx",
            Format::Pdf => "pdf",
            Format::Json => "json",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Format::Csv => "CSV",
            Format::Xlsx => "Excel workbook",
            Format::Pdf => "PDF",
            Format::Json => "JSON",
        }
    }
}
