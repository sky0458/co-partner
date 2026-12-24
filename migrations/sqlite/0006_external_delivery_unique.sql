-- 外部提供方事实全局唯一绑定交付意图；历史事实不允许被另一个项目或授权重复认领。
CREATE UNIQUE INDEX uq_external_delivery_provider_ref ON external_operations(provider_ref) WHERE delivery_id IS NOT NULL AND provider_ref IS NOT NULL;
