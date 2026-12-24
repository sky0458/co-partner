# 19：人工决策与严格失效执行证据
- 32/41 MCP：decision_resolve/list 和 execution_report NEEDS_INPUT 实际闭环，真实lease终结、资源只在明确无外部挂起时释放，原执行不能续租/重放claim；问题、可选项和OWNER回答持久化；不合法选项拒绝，成功解决后原阶段重新领取并带原决策结果及新fence。
- 对账P1：人工声明只能在原execution已经结束且PENDING后生成，绑定实际id/fence/ended_at而非客户端猜测；确认再次核证据创建时刻、完整绑定与原结果；实际有效lease预签STOPPED被拒。存在未核验external_ref或待确认external_operation的执行不能以人工STOPPED释放；测试实际报告external_ref后对账被拒，仍BLOCKED。待对账BLOCKED不能单项pause；Run暂停仍允许已有lease正常流程。对账结果、确认者和时刻持久字段同事务写入。
- 实际本地失败、独立OWNER无外部STOPPED证据、RETRY_WAIT、立即claim拒绝，真实等待10–12秒(首次bounded exponential+jitter)后下一次claim成功且fence增加。无虚构远端状态；真实外部副作用保持未知直到可信adapter以后接入。
- 真实MCP32工具与独立schema，全量Rust41/41、fmt、clippy、架构及8负例、中文字典实际通过，不远端写。
