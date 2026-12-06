if (nzchar(Sys.getenv("WISP_CRAN_MIRROR"))) options(repos = c(CRAN = Sys.getenv("WISP_CRAN_MIRROR")))
if (nzchar(Sys.getenv("WISP_BIOC_MIRROR"))) options(BioC_mirror = Sys.getenv("WISP_BIOC_MIRROR"))
if (nzchar(Sys.getenv("WISP_R_LIBRARY"))) {
  dir.create(Sys.getenv("WISP_R_LIBRARY"), recursive = TRUE, showWarnings = FALSE)
  .libPaths(c(Sys.getenv("WISP_R_LIBRARY"), .libPaths()))
}

if (Sys.getenv("WISP_TOOL") == "install_packages") {
  wanted <- commandArgs(trailingOnly = TRUE)
  if (!length(wanted) || !all(grepl("^[A-Za-z]([A-Za-z0-9.]*[A-Za-z0-9])?$", wanted))) {
    stop("Expected R package names in packages.")
  }
  repos <- getOption("repos")
  if (is.na(repos["CRAN"]) || repos["CRAN"] %in% c("@CRAN@", "")) {
    repos["CRAN"] <- "https://cloud.r-project.org"
    options(repos = repos)
  }
  lib <- .libPaths()[1]
  if (file.access(lib, 2) != 0) {
    lib <- Sys.getenv("R_LIBS_USER")
    dir.create(lib, recursive = TRUE, showWarnings = FALSE)
    .libPaths(c(lib, .libPaths()))
  }
  cat("安装到", lib, "\n")
  on_cran <- intersect(wanted, rownames(available.packages()))
  if (length(on_cran)) install.packages(on_cran, lib = lib)
  rest <- setdiff(wanted, on_cran)
  if (length(rest)) {
    if (!requireNamespace("BiocManager", quietly = TRUE)) install.packages("BiocManager", lib = lib)
    BiocManager::install(rest, lib = lib, update = FALSE, ask = FALSE)
  }
  missing <- wanted[!vapply(wanted, requireNamespace, logical(1), quietly = TRUE)]
  if (length(missing)) {
    cat("没有装上：", paste(missing, collapse = ", "), "\n", file = stderr())
    quit(status = 1)
  }
  cat("已经装好：", paste(wanted, collapse = ", "), "\n")
}
