use ripseek::ast::syntax::LanguageId;

pub const FIXTURES: &[(&str, LanguageId, &str, &str, &str, &str)] = &[
    ("main.go", LanguageId::Go,
        "package demo\nimport \"fmt\"\ntype Widget struct { value int }\nfunc helper() int { return 1 }\nfunc (w Widget) Run() int { return helper() }\n",
        "Run", "method", "func (w Widget) Run() int"),
    ("main.c", LanguageId::C,
        "#include <stdio.h>\ntypedef unsigned Count;\nstruct Widget { int value; };\nint helper(void) { return 1; }\nint *run(void) { helper(); return 0; }\n",
        "run", "function", "int *run(void)"),
    ("main.sh", LanguageId::Bash,
        "source './lib.sh'\nhelper() { echo 1; }\nrun() {\n  helper\n}\n",
        "run", "function", "run()"),
    ("main.rb", LanguageId::Ruby,
        "require_relative 'lib'\nclass Widget\n  def helper\n    1\n  end\n  def run\n    helper()\n  end\nend\n",
        "run", "method", "def run"),
    ("main.php", LanguageId::Php,
        "<?php\nuse Demo\\Widget;\nclass Runner {\n  function helper() { return 1; }\n  public function run() { return $this->helper(); }\n}\n",
        "run", "method", "public function run()"),
];
