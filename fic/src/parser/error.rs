use winnow::error::FromExternalError;

#[derive(Debug, Clone, PartialEq)]
pub enum ParseError {
    UnexpectedToken,
    InvalidSyntax,
    UnknownDeclaration,
    DuplicateDeclaration,
    UndefinedReference,
    InvalidValue,
    AlignmentError{size: u64, page_size: u64},
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::UnexpectedToken => write!(f, "Unexpected token encountered"),
            ParseError::InvalidSyntax => write!(f, "Invalid syntax"),
            ParseError::UnknownDeclaration => write!(f, "Unknown declaration type"),
            ParseError::DuplicateDeclaration => write!(f, "Duplicate declaration found"),
            ParseError::UndefinedReference => write!(f, "Undefined reference encountered"),
            ParseError::InvalidValue => write!(f, "Invalid value provided"),
            ParseError::AlignmentError { size, page_size } => write!(
                f,
                "Alignment error: size {} is not aligned to page size {}",
                size, page_size
            ),
        }
    }
}

impl<I> FromExternalError<I, ParseError> for winnow::error::ContextError {
    fn from_external_error(input: &I, _e: ParseError) -> Self {
        winnow::error::ContextError::default()
    }
}


