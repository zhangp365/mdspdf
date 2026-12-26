use crate::model::LayoutNode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisitControl {
    Continue,
    SkipChildren,
    Stop,
}

pub trait LayoutNodeVisitor {
    fn visit_node(&mut self, node: &LayoutNode) -> VisitControl;
}

pub trait LayoutNodeVisitorMut {
    fn visit_node_mut(&mut self, node: &mut LayoutNode) -> VisitControl;
}

pub fn walk_nodes(
    nodes: &[LayoutNode],
    include_header_footer: bool,
    visitor: &mut impl LayoutNodeVisitor,
) -> VisitControl {
    for node in nodes {
        match visitor.visit_node(node) {
            VisitControl::Stop => return VisitControl::Stop,
            VisitControl::SkipChildren => continue,
            VisitControl::Continue => {}
        }
        let child_res = match node {
            LayoutNode::List(list) => walk_list_children(list, include_header_footer, visitor),
            LayoutNode::Table(table) => walk_table_children(table, include_header_footer, visitor),
            LayoutNode::HeaderFooter(hf) if include_header_footer => {
                walk_nodes(&hf.contents, include_header_footer, visitor)
            }
            _ => VisitControl::Continue,
        };
        if child_res == VisitControl::Stop {
            return VisitControl::Stop;
        }
    }
    VisitControl::Continue
}

pub fn walk_nodes_mut(
    nodes: &mut [LayoutNode],
    include_header_footer: bool,
    visitor: &mut impl LayoutNodeVisitorMut,
) -> VisitControl {
    for node in nodes {
        match visitor.visit_node_mut(node) {
            VisitControl::Stop => return VisitControl::Stop,
            VisitControl::SkipChildren => continue,
            VisitControl::Continue => {}
        }
        let child_res = match node {
            LayoutNode::List(list) => walk_list_children_mut(list, include_header_footer, visitor),
            LayoutNode::Table(table) => {
                walk_table_children_mut(table, include_header_footer, visitor)
            }
            LayoutNode::HeaderFooter(hf) if include_header_footer => {
                walk_nodes_mut(&mut hf.contents, include_header_footer, visitor)
            }
            _ => VisitControl::Continue,
        };
        if child_res == VisitControl::Stop {
            return VisitControl::Stop;
        }
    }
    VisitControl::Continue
}

pub fn any_node(
    nodes: &[LayoutNode],
    include_header_footer: bool,
    predicate: impl Fn(&LayoutNode) -> bool,
) -> bool {
    struct AnyVisitor<F> {
        predicate: F,
        found: bool,
    }
    impl<F: Fn(&LayoutNode) -> bool> LayoutNodeVisitor for AnyVisitor<F> {
        fn visit_node(&mut self, node: &LayoutNode) -> VisitControl {
            if (self.predicate)(node) {
                self.found = true;
                VisitControl::Stop
            } else {
                VisitControl::Continue
            }
        }
    }
    let mut visitor = AnyVisitor {
        predicate,
        found: false,
    };
    walk_nodes(nodes, include_header_footer, &mut visitor);
    visitor.found
}

fn walk_list_children(
    list: &crate::model::ListBlock,
    include_header_footer: bool,
    visitor: &mut impl LayoutNodeVisitor,
) -> VisitControl {
    for item in &list.items {
        if walk_nodes(&item.contents, include_header_footer, visitor) == VisitControl::Stop {
            return VisitControl::Stop;
        }
    }
    VisitControl::Continue
}

fn walk_table_children(
    table: &crate::model::Table,
    include_header_footer: bool,
    visitor: &mut impl LayoutNodeVisitor,
) -> VisitControl {
    for cell in &table.cells {
        if walk_nodes(&cell.contents, include_header_footer, visitor) == VisitControl::Stop {
            return VisitControl::Stop;
        }
    }
    VisitControl::Continue
}

fn walk_list_children_mut(
    list: &mut crate::model::ListBlock,
    include_header_footer: bool,
    visitor: &mut impl LayoutNodeVisitorMut,
) -> VisitControl {
    for item in &mut list.items {
        if walk_nodes_mut(&mut item.contents, include_header_footer, visitor) == VisitControl::Stop
        {
            return VisitControl::Stop;
        }
    }
    VisitControl::Continue
}

fn walk_table_children_mut(
    table: &mut crate::model::Table,
    include_header_footer: bool,
    visitor: &mut impl LayoutNodeVisitorMut,
) -> VisitControl {
    for cell in &mut table.cells {
        if walk_nodes_mut(&mut cell.contents, include_header_footer, visitor) == VisitControl::Stop
        {
            return VisitControl::Stop;
        }
    }
    VisitControl::Continue
}
