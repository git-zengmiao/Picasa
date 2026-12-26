use anyhow::{Context, Result};
use clap::Parser;

use picasa::config::Preferences;

#[derive(Debug, Parser)]
#[command(name = "Picasa", about = "macOS 原生图片浏览器")]
struct Cli {
    /// 要打开的图片或文件夹
    paths: Vec<String>,

    /// 以贴图模式打开
    #[arg(short = 'p', long)]
    pin: bool,

    /// 重置全部偏好设置
    #[arg(long)]
    reset_config: bool,

    /// 打印当前配置路径
    #[arg(long)]
    config_path: bool,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let config_path = Preferences::default_path().context("定位配置目录失败")?;

    if cli.config_path {
        println!("{}", config_path.display());
        return Ok(());
    }
    if cli.reset_config {
        Preferences::reset(&config_path).context("重置配置失败")?;
        println!("已重置默认配置：{}", config_path.display());
        return Ok(());
    }

    let _prefs = Preferences::load(&config_path).context("加载偏好设置失败")?;
    picasa::platform::runtime::run(cli.paths, cli.pin)
}
