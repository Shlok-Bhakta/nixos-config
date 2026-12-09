-- Leet mode: an editor with no assistance, for practice problems.
-- Off while it's on: language servers (and everything riding on them:
-- diagnostics, inlay hints, signature help, references), completion and
-- snippets, autoformat, autopairs, and tabcomplete next-edit suggestions.
-- Syntax highlighting and plain editing stay.
--
-- Toggle: :LeetMode [on|off] or <leader>uX. Start in it: `leet file.py`.

local function set_nes(on)
  local ok, nes = pcall(require, "tabcomplete_nes")
  if ok and nes.config then
    if on and nes.config.enabled ~= false then
      vim.g.leetmode_nes_was = true
      pcall(vim.cmd, "silent TabCompleteNes disable")
    elseif not on and vim.g.leetmode_nes_was then
      vim.g.leetmode_nes_was = nil
      pcall(vim.cmd, "silent TabCompleteNes enable")
    end
  end
end

local function stop_lsp()
  for _, c in ipairs(vim.lsp.get_clients()) do
    c:stop(true)
  end
end

-- Re-run the FileType hooks that start servers for each open buffer.
local function start_lsp()
  for _, b in ipairs(vim.api.nvim_list_bufs()) do
    if vim.api.nvim_buf_is_loaded(b) and vim.bo[b].filetype ~= "" and vim.bo[b].buftype == "" then
      -- All FileType hooks, not just vim.lsp.enable's: rustaceanvim and
      -- friends start their servers from ftplugins.
      vim.api.nvim_exec_autocmds("FileType", { buffer = b, modeline = false })
    end
  end
end

local function apply(on, quiet)
  vim.g.leetmode = on
  vim.g.autoformat = not on
  vim.g.minipairs_disable = on
  vim.diagnostic.enable(not on)
  if on then
    pcall(vim.lsp.inlay_hint.enable, false)
    stop_lsp()
    pcall(function()
      require("blink.cmp").hide()
    end)
  else
    start_lsp()
  end
  set_nes(on)
  if not quiet then
    vim.notify(on and "Leet mode on: you're on your own" or "Leet mode off", vim.log.levels.INFO, { title = "Leet mode" })
  end
end

return {
  {
    "LazyVim/LazyVim",
    init = function()
      vim.api.nvim_create_autocmd("LspAttach", {
        group = vim.api.nvim_create_augroup("leetmode", { clear = true }),
        callback = function(args)
          if vim.g.leetmode then
            local c = vim.lsp.get_client_by_id(args.data.client_id)
            if c then
              vim.schedule(function()
                c:stop(true)
              end)
            end
          end
        end,
      })

      vim.api.nvim_create_user_command("LeetMode", function(a)
        local want = ({ on = true, off = false })[a.args]
        if want == nil then
          want = not vim.g.leetmode
        end
        apply(want)
      end, { nargs = "?", complete = function() return { "on", "off" } end, desc = "Toggle leet mode" })

      vim.api.nvim_create_autocmd("User", {
        pattern = "VeryLazy",
        once = true,
        callback = function()
          -- `leet` starts nvim with g:leetmode set; finish the job once plugins exist.
          if vim.g.leetmode then
            apply(true, true)
          end
          Snacks.toggle({
            id = "leetmode",
            name = "Leet Mode",
            get = function() return vim.g.leetmode == true end,
            set = function(state) apply(state, true) end,
          }):map("<leader>uX")
        end,
      })
    end,
  },
  {
    "saghen/blink.cmp",
    optional = true,
    opts = function(_, opts)
      local prev = opts.enabled
      opts.enabled = function()
        if vim.g.leetmode then
          return false
        end
        if type(prev) == "function" then
          return prev()
        end
        return prev ~= false
      end
    end,
  },
}
