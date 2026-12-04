//! Diagram fixture ported from `docs/design/redesign/src/quartz/docs/templates.tsx`.

use super::{Ramp, RampExt as _, Widgets};
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::{
    AnyElement, Div, InteractiveElement as _, IntoElement, ParentElement as _, Stateful,
    Styled as _, div, prelude::FluentBuilder as _, px,
};

impl Widgets<'_> {
    /// `templates` preview mirrors the documentation's table and four miniature windows.
    pub(crate) fn templates_gallery(&self) -> Stateful<Div> {
        let introduction = self
            .template_col(4.)
            .child(
                div()
                    .ramp(self, Ramp::Title)
                    .text_color(self.palette.text_primary)
                    .child("页面模板"),
            )
            .child(
                "三种模板共用同一个页头、同一个提示条位置、同一套间距令牌。差别只在内容区的排布。",
            );
        let common = self.template_section("共同结构（三种模板都一样）", None).child(self.template_table(&[
            ("部位", "规则"),
            ("内容宽度", "最大 1200 px，超出居中；左右边距 24；顶部 32；底部 32。"),
            ("页头", "左：页面标题（type.title）+ 副信息（body / secondary）。右：页头控件，最右是本页唯一的主操作（如有）。窄窗口下右侧整体换到标题下方，不缩小。"),
            ("子页标签", "在页头内、标题行下方。选中项文字变为 primary，底部 3×16 强调色指示条——与侧边栏、分段控件同一个“选中”语言。"),
            ("页面提示条", "固定在页头之下、第一个区块之上，宽度等于内容宽度。多条时按严重程度纵向排列，间距 8。所有状态提示都只用 InfoBar。"),
            ("区块", "区块之间 24。区块标题 type.subtitle，可带副信息（secondary）与右侧控件。图表区块不放在卡片里，直接画在内容层上；列表、表单、可操作对象放在卡片里。"),
            ("卡片", "卡片之间 12，内边距 16，内部元素之间 12。卡片标题 body_strong；只有一个视觉上突出的主操作。"),
            ("加载", "首次加载：在内容位置画静态骨架，保持最终几何；页头照常显示。刷新：保留内容，超过 300 ms 在副信息里显示进度环 + “正在更新…”。"),
            ("空", "空状态组件放在第一个区块的位置，水平居中；有且只有一个主操作。"),
            ("错误", "页面级（整页无法加载）：错误 InfoBar 放在提示条位置；局部（某区块失败）：错误 InfoBar 替换该区块内容。都带“重试”。"),
        ]));
        let dashboard = self
            .template_col(10.)
            .child(self.template_head(None, "（可无）"))
            .child(self.template_box("页面提示条（InfoBar，可选）", false))
            .child(
                self.template_box("区块 · 概览（统计数字 6/3/2/1 列 + 分类占比条）", false)
                    .min_h(px(50.)),
            )
            .child(
                self.template_box("区块 · 图表（直接在内容层上，不加卡片）", false)
                    .min_h(px(70.)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        self.template_box("卡片 · 列表", false)
                            .flex_grow(3.)
                            .flex_basis(px(0.))
                            .min_h(px(60.)),
                    )
                    .child(
                        self.template_box("卡片 · 队列", false)
                            .flex_grow(2.)
                            .flex_basis(px(0.))
                            .min_h(px(60.)),
                    ),
            );
        let dashboard = self.template_section("A · 仪表盘", Some("今天、本周、自控 · 专注与复盘。顶部是日期 / 范围导航（在页头右侧）；纵向区块流；点开对象时打开右侧面板。"))
            .child(self.template_example(self.template_window(dashboard, None), self.template_notes(&[
                "· 双栏卡片在内容有效宽度 ≥ 720 px 时左右并排（3 : 2），否则上下堆叠。",
                "· 统计数字只允许 6、3、2、1 列，不出现 5 + 1 的孤立格。",
                "· 有效宽度 = 内容宽度 ÷ 文字缩放，200% 文字时会自动按窄窗口排。",
            ])));
        let master = self
            .template_col(10.)
            .child(self.template_head(Some(()), "新建…"))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .gap(px(8.))
                    .child(
                        self.template_box("主：列表 / 树卡片（固定 280–380）", false)
                            .w(px(150.))
                            .flex_shrink_0()
                            .child(self.template_box("选中项（3×16 指示条）", true)),
                    )
                    .child(
                        self.template_box("从：详情卡片 → 切换为编辑视图（带返回）", false)
                            .flex_1(),
                    ),
            );
        let master = self.template_section("B · 主从", Some("分类与规则（规则集、分类、未分类）、自控 · 国策树。左侧列表或树，右侧详情或编辑视图。"))
            .child(self.template_example(self.template_window(master, None), self.template_notes(&[
                "· 有效宽度 < 720 px：只显示一栏。默认显示“主”，选中后显示“从”，“从”顶部带返回按钮（二级视图）。",
                "· 规则文本编辑、粘贴导入在“从”区域内进行（编辑视图），不放进 360 px 面板——TOML 需要至少约 72 列。",
                "· 只有编辑一个对象的少量字段时（新建分类、国策定义）才用右侧面板。",
            ])));
        let form = self.template_col(10.).child(self.template_head(None, "（无）"))
            .child(div().flex().items_start().gap(px(12.)).flex_1()
                .child(self.template_col(4.).w(px(90.)).flex_shrink_0()
                    .child(self.template_box("分组索引 180", true)).child(self.template_box("常规", false)).child(self.template_box("记录", false)))
                .child(self.template_col(8.).flex_1().child(div().ramp(self, Ramp::BodyStrong).child("分组标题（subtitle）"))
                    .child(self.template_box("设置组卡片：多个设置行，行间 1 px 分隔线；子设置缩进并用次级底色", false).min_h(px(90.)))
                    .child(div().ramp(self, Ramp::BodyStrong).child("分组标题")).child(self.template_box("", false).min_h(px(50.)))));
        let form = self.template_section("C · 表单", Some("设置。左侧分组索引，右侧分组卡片铺满剩余宽度。"))
            .child(self.template_example(self.template_window(form, None), self.template_notes(&[
                "· 设置行铺满内容宽度（最大 1200 − 180 − 24），控件靠右，不再出现右侧大片空白。",
                "· 有效宽度 < 720 px：分组索引变为顶部的“跳转到”下拉。",
                "· 一组相关设置是一张卡片，而不是一行一张卡片。",
            ])));
        let panel = self
            .template_col(0.)
            .w(px(170.))
            .flex_shrink_0()
            .border_l_1()
            .border_color(self.palette.stroke_divider)
            .child(
                div()
                    .flex()
                    .items_start()
                    .p(px(8.))
                    .gap(px(4.))
                    .ramp(self, Ramp::Caption)
                    .child(
                        self.template_col(0.)
                            .flex_1()
                            .child(div().ramp(self, Ramp::BodyStrong).child("标题"))
                            .child("副标题"),
                    )
                    .child("✕"),
            )
            .child(
                self.template_box("可滚动内容（分段：小标题 body_strong）", false)
                    .mx(px(8.))
                    .flex_1(),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .p(px(8.))
                    .gap(px(4.))
                    .border_t_1()
                    .border_color(self.palette.stroke_divider)
                    .child(self.template_box("更多", false))
                    .child(div().flex_1())
                    .child(self.template_box("主按钮", true)),
            );
        let panel_page = self
            .template_col(10.)
            .child(self.template_head(None, "主操作"))
            .child(
                self.template_box("页面内容（主区域 ≥ 731 px）", false)
                    .min_h(px(160.)),
            );
        let panel = self.template_section("右侧面板（唯一规格）", Some("今天的详情、标注列表 / 编辑、新建分类、添加外部源、新建链、裁决、结算、国策定义共用。"))
            .child(self.template_example(self.template_window(panel_page, Some(panel.into_any_element())), self.template_table(&[
                ("项", "规则"), ("宽度", "360 px；左侧 1 px 分隔线"),
                ("头部", "标题（subtitle）、可选副标题（caption）、关闭。二级视图左侧加返回。"),
                ("底部", "固定操作栏：次要动作靠左（“更多”、复制等），取消 + 主按钮靠右，主按钮在最右。"),
                ("并排", "窗口 ≥ 1008：主区域放得下 731 px 就并排；放不下先把侧边栏收成 48，仍不够就改浮层。1280 宽打开面板时侧边栏会收起。"),
                ("浮层", "窗口 < 1008：bg.flyout + stroke.surface + shadow.28，贴右边全高。点外部或 Esc 关闭；有未保存改动先弹确认。"),
                ("焦点", "打开后焦点进入面板标题；关闭后回到触发元素。"),
            ])))
            .child("对话框只用于不可逆或需要阻断的确认：删除数据、缩短保留期、熄灭国策、轮换密钥、显示一次性密钥、放弃未保存更改。");
        div()
            .id("templates-gallery")
            .size_full()
            .overflow_y_scroll()
            .bg(self.palette.bg_base)
            .p(self.metrics.space.xxxl)
            .pb(px(48.))
            .ramp(self, Ramp::Body)
            .text_color(self.palette.text_secondary)
            .child(
                self.template_col(40.)
                    .max_w(self.metrics.layout.max_content_width)
                    .mx_auto()
                    .child(introduction)
                    .child(common)
                    .child(dashboard)
                    .child(master)
                    .child(form)
                    .child(panel),
            )
    }

    fn template_col(&self, gap: f32) -> Div {
        div().flex().flex_col().min_w(px(0.)).gap(px(gap))
    }

    fn template_section(&self, title: &str, description: Option<&str>) -> Div {
        self.template_col(16.).child(
            self.template_col(4.)
                .child(
                    div()
                        .ramp(self, Ramp::Subtitle)
                        .text_color(self.palette.text_primary)
                        .child(title.to_owned()),
                )
                .when_some(description, |head, text| {
                    head.child(div().max_w(px(820.)).child(text.to_owned()))
                }),
        )
    }

    fn template_box(&self, label: &str, accent: bool) -> Div {
        self.template_col(4.)
            .ramp(self, Ramp::Caption)
            .border_1()
            .when(!accent, |body| body.border_dashed())
            .border_color(self.palette.stroke_control_strong)
            .rounded(px(6.))
            .p(px(8.))
            .bg(self.palette.fill_card)
            .child(label.to_owned())
            .when(accent, |body| {
                body.border_color(self.palette.accent_fill)
                    .bg(self.palette.accent_fill_subtle)
            })
    }

    fn template_head(&self, tabs: Option<()>, action: &str) -> Div {
        self.template_col(4.)
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(8.))
                    .child(
                        self.template_col(0.)
                            .flex_1()
                            .child(
                                div()
                                    .ramp(self, Ramp::Subtitle)
                                    .text_color(self.palette.text_primary)
                                    .child("页面标题"),
                            )
                            .child(
                                div()
                                    .ramp(self, Ramp::Caption)
                                    .child("副信息（日期、范围、总计）"),
                            ),
                    )
                    .child(self.template_box("页头控件 · 次要", false))
                    .child(self.template_box(action, true)),
            )
            .when(tabs.is_some(), |head| {
                head.child(
                    div()
                        .flex()
                        .gap(px(12.))
                        .ramp(self, Ramp::Caption)
                        .child(
                            div()
                                .pb(px(2.))
                                .border_b(px(3.))
                                .border_color(self.palette.accent_fill)
                                .child("子页 1"),
                        )
                        .child("子页 2")
                        .child("子页 3"),
                )
            })
    }

    fn template_window(&self, content: impl IntoElement, panel: Option<AnyElement>) -> Div {
        let collapsed = panel.is_some();
        self.template_col(0.)
            .h(px(380.))
            .border_1()
            .border_color(self.palette.stroke_card)
            .rounded(px(8.))
            .overflow_hidden()
            .bg(self.palette.bg_base)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(22.))
                    .flex_shrink_0()
                    .px(px(10.))
                    .ramp(self, Ramp::Caption)
                    .text_color(self.palette.text_tertiary)
                    .child("标题栏 32"),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .child(
                        self.template_col(6.)
                            .w(px(if collapsed { 26. } else { 110. }))
                            .flex_shrink_0()
                            .p(px(6.))
                            .ramp(self, Ramp::Caption)
                            .text_color(self.palette.text_tertiary)
                            .child(if collapsed { "48" } else { "侧边栏 240" }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w(px(0.))
                            .bg(self.palette.fill_layer)
                            .rounded_tl(px(8.))
                            .border_t_1()
                            .border_l_1()
                            .border_color(self.palette.stroke_card)
                            .child(
                                self.template_col(10.)
                                    .flex_1()
                                    .py(px(14.))
                                    .px(px(16.))
                                    .child(content),
                            )
                            .children(panel),
                    ),
            )
    }

    fn template_example(&self, window: impl IntoElement, note: impl IntoElement) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap(px(16.))
            .child(
                div()
                    .flex_grow(2.)
                    .flex_basis(px(520.))
                    .min_w(px(0.))
                    .child(window),
            )
            .child(
                div()
                    .flex_grow(1.)
                    .flex_basis(px(300.))
                    .min_w(px(0.))
                    .child(note),
            )
    }

    fn template_notes(&self, notes: &[&str]) -> Div {
        self.template_col(8.)
            .children(notes.iter().map(|text| div().child((*text).to_owned())))
    }

    fn template_table(&self, rows: &[(&str, &str)]) -> Div {
        self.card()
            .flex()
            .flex_col()
            .overflow_hidden()
            .children(rows.iter().enumerate().map(|(index, (label, text))| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .py(px(8.))
                    .px(px(16.))
                    .when(index > 0, |row| {
                        row.border_t_1().border_color(self.palette.stroke_divider)
                    })
                    .when(index == 0, |row| row.ramp(self, Ramp::Caption))
                    .child(
                        div()
                            .w(px(220.))
                            .flex_shrink_0()
                            .when(index > 0, |label| {
                                label
                                    .ramp(self, Ramp::BodyStrong)
                                    .text_color(self.palette.text_primary)
                            })
                            .child((*label).to_owned()),
                    )
                    .child(div().flex_1().min_w(px(0.)).child((*text).to_owned()))
            }))
    }
}
