//! Downloads with pinned revisions and checksums.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

pub struct Download {
    /// Path below the cache.
    pub path: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
}

pub const LONGMEMEVAL: Download = Download {
    path: "longmemeval/longmemeval_s_cleaned.json",
    url: "https://huggingface.co/datasets/xiaowu0162/longmemeval-cleaned/resolve/98d7416c24c778c2fee6e6f3006e7a073259d48f/longmemeval_s_cleaned.json",
    sha256: "d6f21ea9d60a0d56f34a05b609c79c88a451d2ae03597821ea3d5a9678c3a442",
};

pub const LOCOMO: Download = Download {
    path: "locomo/locomo10.json",
    url: "https://raw.githubusercontent.com/snap-research/locomo/3eb6f2c585f5e1699204e3c3bdf7adc5c28cb376/data/locomo10.json",
    sha256: "79fa87e90f04081343b8c8debecb80a9a6842b76a7aa537dc9fdf651ea698ff4",
};

/// Configuration, tokenizer and weights.
pub const STATIC_MODEL: [Download; 3] = [
    Download {
        path: "potion-retrieval-32M/config.json",
        url: "https://huggingface.co/minishlab/potion-retrieval-32M/resolve/6fc8051fab2a1e0ee76689cf08c853792ac285e7/config.json",
        sha256: "63c00d90824c832c04ec1d02b6a983fb90489bf049f29fbff15ba481b8a432ee",
    },
    Download {
        path: "potion-retrieval-32M/tokenizer.json",
        url: "https://huggingface.co/minishlab/potion-retrieval-32M/resolve/6fc8051fab2a1e0ee76689cf08c853792ac285e7/tokenizer.json",
        sha256: "7d75cbc54318138807c401b0f0c9721117c628b39de8e8e0edb6cb17e0ee7d18",
    },
    Download {
        path: "potion-retrieval-32M/model.safetensors",
        url: "https://huggingface.co/minishlab/potion-retrieval-32M/resolve/6fc8051fab2a1e0ee76689cf08c853792ac285e7/model.safetensors",
        sha256: "07609e5bd33aad37900b3fd62f4ec96f6daec88ca4d46b9d8b928bfababf6ea0",
    },
];

/// Configuration, tokenizer, special tokens, configuration of the tokenizer and weights.
pub const TRANSFORMER_MODEL: [Download; 5] = [
    Download {
        path: "arctic-embed-xs/config.json",
        url: "https://huggingface.co/Snowflake/snowflake-arctic-embed-xs/resolve/d8c86521100d3556476a063fc2342036d45c106f/config.json",
        sha256: "d7d071046ab952af96b7abad788db7ab3fc997b465e1b9914ff39707092254ec",
    },
    Download {
        path: "arctic-embed-xs/tokenizer.json",
        url: "https://huggingface.co/Snowflake/snowflake-arctic-embed-xs/resolve/d8c86521100d3556476a063fc2342036d45c106f/tokenizer.json",
        sha256: "91f1def9b9391fdabe028cd3f3fcc4efd34e5d1f08c3bf2de513ebb5911a1854",
    },
    Download {
        path: "arctic-embed-xs/special_tokens_map.json",
        url: "https://huggingface.co/Snowflake/snowflake-arctic-embed-xs/resolve/d8c86521100d3556476a063fc2342036d45c106f/special_tokens_map.json",
        sha256: "5d5b662e421ea9fac075174bb0688ee0d9431699900b90662acd44b2a350503a",
    },
    Download {
        path: "arctic-embed-xs/tokenizer_config.json",
        url: "https://huggingface.co/Snowflake/snowflake-arctic-embed-xs/resolve/d8c86521100d3556476a063fc2342036d45c106f/tokenizer_config.json",
        sha256: "9ca59277519f6e3692c8685e26b94d4afca2d5438deff66483db495e48735810",
    },
    Download {
        path: "arctic-embed-xs/model.onnx",
        url: "https://huggingface.co/Snowflake/snowflake-arctic-embed-xs/resolve/d8c86521100d3556476a063fc2342036d45c106f/onnx/model.onnx",
        sha256: "cf2698d30ff05da02c70a088313bad56e5c2f401d734cb24a8390d446111936c",
    },
];

/// The model the neutral dense baseline uses.
pub const BGE_MODEL: [Download; 5] = [
    Download {
        path: "bge-small/config.json",
        url: "https://huggingface.co/BAAI/bge-small-en-v1.5/resolve/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/config.json",
        sha256: "094f8e891b932f2000c92cfc663bac4c62069f5d8af5b5278c4306aef3084750",
    },
    Download {
        path: "bge-small/tokenizer.json",
        url: "https://huggingface.co/BAAI/bge-small-en-v1.5/resolve/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/tokenizer.json",
        sha256: "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
    },
    Download {
        path: "bge-small/special_tokens_map.json",
        url: "https://huggingface.co/BAAI/bge-small-en-v1.5/resolve/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/special_tokens_map.json",
        sha256: "b6d346be366a7d1d48332dbc9fdf3bf8960b5d879522b7799ddba59e76237ee3",
    },
    Download {
        path: "bge-small/tokenizer_config.json",
        url: "https://huggingface.co/BAAI/bge-small-en-v1.5/resolve/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/tokenizer_config.json",
        sha256: "9261e7d79b44c8195c1cada2b453e55b00aeb81e907a6664974b4d7776172ab3",
    },
    Download {
        path: "bge-small/model.onnx",
        url: "https://huggingface.co/BAAI/bge-small-en-v1.5/resolve/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/onnx/model.onnx",
        sha256: "828e1496d7fabb79cfa4dcd84fa38625c0d3d21da474a00f08db0f559940cf35",
    },
];

/// Configuration, tokenizer, special tokens, configuration of the tokenizer, and weights as eight-bit numbers.
pub const RERANKER: [Download; 5] = [
    Download {
        path: "ms-marco-minilm/config.json",
        url: "https://huggingface.co/cross-encoder/ms-marco-MiniLM-L6-v2/resolve/233902d25c440f23af6f7d6e94d2946bac0bee0a/config.json",
        sha256: "380e02c93f431831be65d99a4e7e5f67c133985bf2e77d9d4eba46847190bacc",
    },
    Download {
        path: "ms-marco-minilm/tokenizer.json",
        url: "https://huggingface.co/cross-encoder/ms-marco-MiniLM-L6-v2/resolve/233902d25c440f23af6f7d6e94d2946bac0bee0a/tokenizer.json",
        sha256: "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
    },
    Download {
        path: "ms-marco-minilm/special_tokens_map.json",
        url: "https://huggingface.co/cross-encoder/ms-marco-MiniLM-L6-v2/resolve/233902d25c440f23af6f7d6e94d2946bac0bee0a/special_tokens_map.json",
        sha256: "3c3507f36dff57bce437223db3b3081d1e2b52ec3e56ee55438193ecb2c94dd6",
    },
    Download {
        path: "ms-marco-minilm/tokenizer_config.json",
        url: "https://huggingface.co/cross-encoder/ms-marco-MiniLM-L6-v2/resolve/233902d25c440f23af6f7d6e94d2946bac0bee0a/tokenizer_config.json",
        sha256: "a5c2e5a7b1a29a0702cd28c08a399b5ecc110c263009d17f7e3b415f25905fd8",
    },
    Download {
        path: "ms-marco-minilm/model_quantized.onnx",
        url: "https://huggingface.co/Xenova/ms-marco-MiniLM-L-6-v2/resolve/a09144355adeed5f58c8ed011d209bf8ee5a1fec/onnx/model_quantized.onnx",
        sha256: "e9d8ebf845c413e981c175bfe49a3bfa9b3dcce2a3ba54875ee5df5a58639fbe",
    },
];

/// Downloads a file unless it is in the cache. It gets its name only after the checksum matched.
pub fn fetch(cache: &Path, file: &Download) -> Result<()> {
    if cache.join(file.path).exists() {
        verified(cache, file)?;
        println!("{} is in the cache", file.path);
        return Ok(());
    }
    println!("fetching {}", file.url);
    let target = cache.join(file.path);
    let partial = target.with_extension("part");
    fs::create_dir_all(target.parent().context("a download without a folder")?)?;
    let response = ureq::get(file.url).call()?;
    let mut writer = File::create(&partial)?;
    let sum = copy_hashed(&mut response.into_body().into_reader(), &mut writer)?;
    ensure!(
        sum == file.sha256,
        "{} has the checksum {sum} instead of {}",
        file.url,
        file.sha256
    );
    fs::rename(&partial, &target)?;
    println!("{} {sum}", file.path);
    Ok(())
}

/// The path of a cached file whose checksum was compared just now.
pub fn verified(cache: &Path, file: &Download) -> Result<PathBuf> {
    let path = cache.join(file.path);
    let mut reader = File::open(&path).with_context(|| {
        format!(
            "{} is missing; run `memoryd-bench fetch` first",
            path.display()
        )
    })?;
    let sum = copy_hashed(&mut reader, &mut io::sink())?;
    ensure!(
        sum == file.sha256,
        "{} is damaged; delete it and fetch it again",
        path.display()
    );
    Ok(path)
}

fn copy_hashed(reader: &mut impl Read, writer: &mut impl Write) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(hex(&hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
        writer.write_all(&buffer[..read])?;
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_file_is_refused() {
        let cache = tempfile::tempdir().unwrap();
        let file = Download {
            path: "x/file",
            url: "",
            // SHA-256 of "abc".
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        assert!(verified(cache.path(), &file).is_err());
        fs::create_dir(cache.path().join("x")).unwrap();
        fs::write(cache.path().join("x/file"), "abc").unwrap();
        assert!(verified(cache.path(), &file).is_ok());
        fs::write(cache.path().join("x/file"), "abd").unwrap();
        assert!(verified(cache.path(), &file).is_err());
    }
}
