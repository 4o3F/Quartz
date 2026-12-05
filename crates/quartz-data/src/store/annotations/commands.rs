use quartz_types::{AnnotationId, AnnotationKind, AnnotationValues};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateAnnotation {
    pub uuid: AnnotationId,
    pub kind: AnnotationKind,
    pub values: AnnotationValues,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateAnnotation {
    pub uuid: AnnotationId,
    pub kind: Option<AnnotationKind>,
    pub values: AnnotationValues,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateAnnotations {
    pub entities: Vec<CreateAnnotation>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateAnnotations {
    pub entities: Vec<UpdateAnnotation>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteAnnotations {
    pub uuids: Vec<AnnotationId>,
}
